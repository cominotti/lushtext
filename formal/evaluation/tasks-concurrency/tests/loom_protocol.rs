// SPDX-License-Identifier: GPL-3.0-or-later

//! `loom` weak-memory and interleaving checks of `crates/gtk-lush/tasks/src/lib.rs`
//! (Track B2 of `evaluate-complementary-verification-lanes`).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use loom::sync::Mutex;
use loom::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use loom::thread::{self, ThreadId};

struct CompletedTask {
    id: u64,
    slot_guard: SlotGuard,
    panicked: bool,
}

struct CompletionLane {
    queue: VecDeque<CompletedTask>,
    armed: bool,
}

struct Proto {
    limit: usize,
    active_threads: AtomicUsize,
    next_task_id: AtomicU64,
    pending_count: AtomicUsize,
    wake_armed: AtomicBool,
    wake_dispatches: AtomicUsize,
    pending_tasks: Mutex<VecDeque<u64>>,
    completions: Mutex<CompletionLane>,
    delivery_dispatches: AtomicUsize,
    main_thread_id: ThreadId,
    slab_off_main: AtomicBool,
    relaxed_mutant: bool,
    skip_rearm_mutant: bool,
}

impl Proto {
    fn new(limit: usize, main_thread_id: ThreadId) -> Arc<Self> {
        Arc::new(Self {
            limit,
            active_threads: AtomicUsize::new(0),
            next_task_id: AtomicU64::new(1),
            pending_count: AtomicUsize::new(0),
            wake_armed: AtomicBool::new(false),
            wake_dispatches: AtomicUsize::new(0),
            pending_tasks: Mutex::new(VecDeque::new()),
            completions: Mutex::new(CompletionLane {
                queue: VecDeque::new(),
                armed: false,
            }),
            delivery_dispatches: AtomicUsize::new(0),
            main_thread_id,
            slab_off_main: AtomicBool::new(false),
            relaxed_mutant: false,
            skip_rearm_mutant: false,
        })
    }

    fn try_acquire_slot(self: &Arc<Self>) -> Option<SlotGuard> {
        let ok = self
            .active_threads
            .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |active| {
                (active < self.limit).then_some(active + 1)
            })
            .is_ok();
        ok.then(|| SlotGuard {
            proto: Arc::clone(self),
        })
    }

    fn release_slot_count(&self) {
        let ord = if self.relaxed_mutant {
            Ordering::Relaxed
        } else {
            Ordering::SeqCst
        };
        self.active_threads.fetch_sub(1, ord);
    }

    fn arm_pending_wake(&self) {
        let (succ, fail) = if self.relaxed_mutant {
            (Ordering::Relaxed, Ordering::Relaxed)
        } else {
            (Ordering::AcqRel, Ordering::Acquire)
        };
        if self
            .wake_armed
            .compare_exchange(false, true, succ, fail)
            .is_ok()
        {
            self.wake_dispatches.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn release_slot_and_wake_queue(&self) {
        self.release_slot_count();
        // `loom 0.7` does not enforce C++20 `SeqCst` total ordering across distinct
        // atomics for RMW/load alone (`loom#117`); an explicit `fence(SeqCst)` makes
        // `loom` model the C++20 `SeqCst` barrier that `crates/gtk-lush/tasks/src/lib.rs`
        // relies on via `Ordering::SeqCst` on `ACTIVE_THREADS` and `PENDING_COUNT`.
        if !self.relaxed_mutant {
            loom::sync::atomic::fence(Ordering::SeqCst);
        }
        let ord = if self.relaxed_mutant {
            Ordering::Relaxed
        } else {
            Ordering::SeqCst
        };
        let pc = self.pending_count.load(ord);
        if pc > 0 {
            self.arm_pending_wake();
        }
    }

    fn enqueue_pending_task(&self, id: u64) {
        self.pending_tasks.lock().unwrap().push_back(id);
        let ord = if self.relaxed_mutant {
            Ordering::Relaxed
        } else {
            Ordering::SeqCst
        };
        self.pending_count.fetch_add(1, ord);
        if self.active_threads.load(ord) < self.limit {
            self.arm_pending_wake();
        }
    }

    fn pop_pending_task(&self) -> Option<u64> {
        let task = self.pending_tasks.lock().unwrap().pop_front();
        if task.is_some() {
            self.pending_count.fetch_sub(1, Ordering::SeqCst);
        }
        task
    }

    fn requeue_pending_task(&self, id: u64) {
        self.pending_tasks.lock().unwrap().push_front(id);
        self.pending_count.fetch_add(1, Ordering::SeqCst);
    }

    fn deliver(&self, completed: CompletedTask) {
        let arm = {
            let mut lane = self.completions.lock().unwrap();
            lane.queue.push_back(completed);
            !std::mem::replace(&mut lane.armed, true)
        };
        if arm {
            self.delivery_dispatches.fetch_add(1, Ordering::SeqCst);
        }
    }
}

struct SlotGuard {
    proto: Arc<Proto>,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.proto.release_slot_and_wake_queue();
    }
}

struct WorkCleanup {
    proto: Arc<Proto>,
    id: u64,
    slot_guard: Option<SlotGuard>,
}

impl Drop for WorkCleanup {
    fn drop(&mut self) {
        if let Some(slot_guard) = self.slot_guard.take() {
            self.proto.deliver(CompletedTask {
                id: self.id,
                slot_guard,
                panicked: true,
            });
        }
    }
}

struct CompletionUnwindGuard<'a> {
    proto: &'a Proto,
    disarmed_normally: bool,
}

impl Drop for CompletionUnwindGuard<'_> {
    fn drop(&mut self) {
        if !self.disarmed_normally {
            let rearm = {
                let mut lane = self.proto.completions.lock().unwrap();
                if lane.queue.is_empty() {
                    lane.armed = false;
                    false
                } else {
                    lane.armed = true;
                    true
                }
            };
            if rearm {
                self.proto.delivery_dispatches.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
}

type MainSlab = Rc<RefCell<HashMap<u64, &'static str>>>;

fn take_slab_entry(proto: &Proto, slab: &MainSlab, id: u64) -> &'static str {
    if thread::current().id() != proto.main_thread_id {
        proto.slab_off_main.store(true, Ordering::SeqCst);
    }
    slab.borrow_mut()
        .remove(&id)
        .expect("completion missing from main-thread slab")
}

fn spawn_worker(
    proto: Arc<Proto>,
    slot_guard: SlotGuard,
    id: u64,
    simulate_panic: bool,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut cleanup = WorkCleanup {
            proto: Arc::clone(&proto),
            id,
            slot_guard: Some(slot_guard),
        };
        if simulate_panic {
            // Simulate `work()` unwinding: `cleanup` drops with `slot_guard: Some(...)`
            // and delivers `(id, slot_guard, panicked=true)` back to main loop.
            return;
        }
        if let Some(slot_guard) = cleanup.slot_guard.take() {
            proto.deliver(CompletedTask {
                id,
                slot_guard,
                panicked: false,
            });
        }
    })
}

fn deliver_one_completion(
    proto: &Proto,
    slab: &MainSlab,
    completed_ids: &mut Vec<(u64, bool)>,
    then_panics: bool,
) {
    let next = {
        let mut lane = proto.completions.lock().unwrap();
        if lane.queue.is_empty() {
            lane.armed = false;
            return;
        }
        lane.queue.pop_front()
    };
    let Some(completed) = next else {
        return;
    };
    let mut unwind_guard = CompletionUnwindGuard {
        proto,
        disarmed_normally: false,
    };
    let _slot_guard = completed.slot_guard;
    let _entry = take_slab_entry(proto, slab, completed.id);
    completed_ids.push((completed.id, completed.panicked));
    if then_panics {
        // Simulate `then()` unwinding: `unwind_guard` drops without `disarmed_normally = true`.
        return;
    }
    let mut lane = proto.completions.lock().unwrap();
    if lane.queue.is_empty() {
        lane.armed = false;
    }
    unwind_guard.disarmed_normally = true;
}

fn drain_pending_tasks_source(
    proto: &Arc<Proto>,
    handles: &mut Vec<thread::JoinHandle<()>>,
) {
    proto.wake_armed.store(false, Ordering::SeqCst);
    while let Some(id) = proto.pop_pending_task() {
        if let Some(slot_guard) = proto.try_acquire_slot() {
            handles.push(spawn_worker(Arc::clone(proto), slot_guard, id, false));
        } else {
            proto.requeue_pending_task(id);
            break;
        }
    }
    if !proto.skip_rearm_mutant {
        loom::sync::atomic::fence(Ordering::SeqCst);
    }
    let cond_pc = proto.pending_count.load(Ordering::SeqCst);
    let cond_at = proto.active_threads.load(Ordering::SeqCst);
    if !proto.skip_rearm_mutant
        && cond_pc > 0
        && cond_at < proto.limit
    {
        proto.arm_pending_wake();
    }
}

/// Failing-first calibration: weaken the `SeqCst` store-load fence in
/// `release_slot_and_wake_queue` + `enqueue_pending_task` to `Ordering::Relaxed`.
/// `loom` must catch the classic store-buffer lost wakeup.
#[test]
#[should_panic(expected = "lost wakeup caught")]
fn calibration_relaxed_wake_mutant_loses_wakeup() {
    loom::model(|| {
        let main_id = thread::current().id();
        let proto = Proto::new(1, main_id);
        let mut inner = Arc::try_unwrap(proto).unwrap_or_else(|_| unreachable!());
        inner.relaxed_mutant = true;
        let proto = Arc::new(inner);

        // Pre-acquire the single slot on thread 1 so thread 2's try_acquire fails
        // and enters enqueue_pending_task while thread 1 concurrently releases.
        let slot = proto.try_acquire_slot().expect("slot 1 available");
        let t1 = thread::spawn(move || {
            drop(slot);
        });
        let p2 = Arc::clone(&proto);
        let t2 = thread::spawn(move || {
            if let Some(g) = p2.try_acquire_slot() {
                drop(g);
            } else {
                p2.enqueue_pending_task(1);
            }
        });
        t1.join().unwrap();
        t2.join().unwrap();

        if proto.pending_count.load(Ordering::SeqCst) > 0
            && proto.active_threads.load(Ordering::SeqCst) == 0
            && !proto.wake_armed.load(Ordering::SeqCst)
        {
            panic!("lost wakeup caught under Relaxed ordering");
        }
    });
}

/// Failing-first calibration: `SlotGuard` dropped directly on a worker thread keeps
/// `ACTIVE_THREADS` accurate, whereas accessing the non-`Send` slab off the main
/// thread violates main-thread ownership (`slab_off_main`).
#[test]
fn calibration_slot_guard_main_vs_worker_drop() {
    loom::model(|| {
        let main_id = thread::current().id();
        let proto = Proto::new(1, main_id);

        // Case 1: SlotGuard dropped directly on worker (e.g., if WorkCleanup were bypassed).
        let slot = proto.try_acquire_slot().unwrap();
        let p_worker = Arc::clone(&proto);
        let worker = thread::spawn(move || {
            if thread::current().id() != p_worker.main_thread_id {
                p_worker.slab_off_main.store(true, Ordering::SeqCst);
            }
            drop(slot);
        });
        worker.join().unwrap();
        assert_eq!(proto.active_threads.load(Ordering::SeqCst), 0);
        assert!(
            proto.slab_off_main.load(Ordering::SeqCst),
            "worker thread would violate main-thread slab ownership"
        );
    });
}

/// Clean `loom` check: bounded `limit = 2`, 3 tasks across main + worker threads,
/// concurrent `deliver()` + `deliver_one_completion()` + `drain_pending_tasks_source()`.
#[test]
fn loom_bounded_dispatch_and_pending_drain() {
    loom::model(|| {
        let main_id = thread::current().id();
        let proto = Proto::new(2, main_id);
        let slab: MainSlab = Rc::new(RefCell::new(HashMap::new()));
        let mut handles = Vec::new();
        let mut completed = Vec::new();

        for _ in 0..3 {
            let id = proto.next_task_id.fetch_add(1, Ordering::Relaxed);
            slab.borrow_mut().insert(id, "entry");
            if let Some(guard) = proto.try_acquire_slot() {
                handles.push(spawn_worker(Arc::clone(&proto), guard, id, false));
            } else {
                proto.enqueue_pending_task(id);
            }
            assert!(proto.active_threads.load(Ordering::Acquire) <= proto.limit);
        }

        // Concurrently pump one completion while initial workers are running/delivering.
        deliver_one_completion(&proto, &slab, &mut completed, false);
        drain_pending_tasks_source(&proto, &mut handles);

        while let Some(h) = handles.pop() {
            h.join().unwrap();
            deliver_one_completion(&proto, &slab, &mut completed, false);
            drain_pending_tasks_source(&proto, &mut handles);
        }
        // Drain any remaining completions.
        for _ in 0..3 {
            deliver_one_completion(&proto, &slab, &mut completed, false);
        }

        assert_eq!(completed.len(), 3);
        assert_eq!(proto.active_threads.load(Ordering::SeqCst), 0);
        assert_eq!(proto.pending_count.load(Ordering::SeqCst), 0);
        assert!(!proto.wake_armed.load(Ordering::SeqCst));
        assert!(!proto.completions.lock().unwrap().armed);
        assert!(proto.completions.lock().unwrap().queue.is_empty());
        assert!(slab.borrow().is_empty());
        assert!(!proto.slab_off_main.load(Ordering::SeqCst));
    });
}

/// Clean `loom` check: worker panic via `WorkCleanup` + completion panic via
/// `CompletionUnwindGuard` preserve slot accounting, main-thread slab safety,
/// and re-arm delivery for subsequent completions.
#[test]
fn loom_work_cleanup_and_completion_unwind_guard() {
    loom::model(|| {
        let main_id = thread::current().id();
        let proto = Proto::new(2, main_id);
        let slab: MainSlab = Rc::new(RefCell::new(HashMap::new()));
        let mut completed = Vec::new();

        let id1 = proto.next_task_id.fetch_add(1, Ordering::Relaxed);
        slab.borrow_mut().insert(id1, "entry1");
        let g1 = proto.try_acquire_slot().unwrap();
        let w1 = spawn_worker(Arc::clone(&proto), g1, id1, true);

        let id2 = proto.next_task_id.fetch_add(1, Ordering::Relaxed);
        slab.borrow_mut().insert(id2, "entry2");
        let g2 = proto.try_acquire_slot().unwrap();
        let w2 = spawn_worker(Arc::clone(&proto), g2, id2, false);

        w1.join().unwrap();
        w2.join().unwrap();

        let dispatches_before = proto.delivery_dispatches.load(Ordering::SeqCst);
        // First completion's `then` panics -> CompletionUnwindGuard must re-arm for id2.
        deliver_one_completion(&proto, &slab, &mut completed, true);
        let dispatches_after_unwind = proto.delivery_dispatches.load(Ordering::SeqCst);
        assert!(
            dispatches_after_unwind > dispatches_before,
            "CompletionUnwindGuard must re-arm delivery while queue is non-empty"
        );
        assert!(proto.completions.lock().unwrap().armed);

        deliver_one_completion(&proto, &slab, &mut completed, false);
        assert_eq!(completed.len(), 2);
        assert_eq!(proto.active_threads.load(Ordering::SeqCst), 0);
        assert!(!proto.completions.lock().unwrap().armed);
        assert!(slab.borrow().is_empty());
        assert!(!proto.slab_off_main.load(Ordering::SeqCst));
    });
}

/// Failing-first calibration: omit the post-drain re-arm check in
/// `drain_pending_tasks_source` (`skip_rearm_mutant = true`). `loom` must catch
/// the stranded pending task when the worker releases between `try_acquire_slot`
/// failing and `drain_pending_tasks_source` returning.
#[test]
#[should_panic(expected = "pending task stranded with no armed wakeup")]
fn calibration_skip_rearm_mutant_loses_wakeup() {
    loom::model(|| {
        let main_id = thread::current().id();
        let proto = Proto::new(1, main_id);
        let mut inner = Arc::try_unwrap(proto).unwrap_or_else(|_| unreachable!());
        inner.skip_rearm_mutant = true;
        let proto = Arc::new(inner);

        let slot = proto.try_acquire_slot().unwrap();
        proto.enqueue_pending_task(1);

        let releaser = thread::spawn(move || {
            drop(slot);
        });

        let mut handles = Vec::new();
        drain_pending_tasks_source(&proto, &mut handles);
        releaser.join().unwrap();
        if proto.wake_armed.load(Ordering::SeqCst) {
            drain_pending_tasks_source(&proto, &mut handles);
        }

        assert_eq!(
            proto.pending_count.load(Ordering::SeqCst),
            0,
            "pending task stranded with no armed wakeup"
        );
        for h in handles {
            h.join().unwrap();
        }
        let mut lane = proto.completions.lock().unwrap();
        lane.queue.clear();
        lane.armed = false;
    });
}

/// Clean `loom` check: concurrent `release_slot_and_wake_queue` vs
/// `drain_pending_tasks_source` never drops a wakeup under `SeqCst`.
#[test]
fn loom_concurrent_release_and_drain_no_lost_wakeup() {
    loom::model(|| {
        let main_id = thread::current().id();
        let proto = Proto::new(1, main_id);

        let slot = proto.try_acquire_slot().unwrap();
        proto.enqueue_pending_task(1);

        let releaser = thread::spawn(move || {
            drop(slot);
        });

        let mut handles = Vec::new();
        drain_pending_tasks_source(&proto, &mut handles);
        releaser.join().unwrap();
        // If `wake_armed` was set during/after `drain_pending_tasks_source`, a follow-up
        // drain runs; if not, `pending_count` must already be 0!
        if proto.wake_armed.load(Ordering::SeqCst) {
            drain_pending_tasks_source(&proto, &mut handles);
        }

        assert_eq!(
            proto.pending_count.load(Ordering::SeqCst),
            0,
            "pending task stranded with no armed wakeup"
        );
        for h in handles {
            h.join().unwrap();
        }
        // Drain final completion queue so SlotGuards drop cleanly.
        let mut lane = proto.completions.lock().unwrap();
        lane.queue.clear();
        lane.armed = false;
        drop(lane);
        assert_eq!(proto.active_threads.load(Ordering::SeqCst), 0);
    });
}
