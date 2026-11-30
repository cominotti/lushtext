// SPDX-License-Identifier: MIT OR Apache-2.0

//! Bounded background task dispatch helpers for gtk-rs applications.
//!
//! `spawn_blocking_then` runs blocking work on a background thread, applies a
//! small process-wide concurrency limit, and returns the result to GLib's main
//! loop. Non-`Send` GTK-thread state and completion callbacks stay on the
//! calling GTK thread inside a thread-local slab, keyed by task id, so worker
//! panics never drop non-`Send` state on a worker thread.
//!
//! Completions are delivered from one GLib source at [`completion_priority`],
//! one completion per main-loop dispatch, in the order the workers finished,
//! yielding to lower priorities after eight in a row or 16 ms of them.
//! That priority sits one step above `GtkTextView`'s incremental validation
//! idle, so a completion does not wait for a text view to lay out a large
//! buffer, and below frames, resizes and input, which it never delays. See
//! [`completion_priority`] for the contract.
//!
//! The crate deliberately keeps application freshness rules out of the worker
//! dispatcher. Use `FreshnessToken` to make generation checks typed, then keep
//! the actual tab, path, search, or persistence policy beside the caller.
//!
//! # Example
//!
//! ```no_run
//! use gtk_lush_tasks::{FreshnessToken, spawn_blocking_then};
//!
//! let requested = FreshnessToken::new(7);
//! let current = FreshnessToken::new(7);
//!
//! spawn_blocking_then(
//!     requested,
//!     || String::from("loaded text"),
//!     move |token, text| {
//!         if let Ok(fresh) = token.accept(current, text) {
//!             assert_eq!(fresh.into_inner(), "loaded text");
//!         }
//!     },
//! );
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use glib::Object;
use glib::prelude::*;

/// Default maximum number of concurrent background workers.
///
/// The limit is intentionally small. GTK applications often spawn blocking
/// work from UI bursts such as session restore or tree expansion, and bounded
/// dispatch avoids turning slow filesystems into unbounded thread and memory
/// pressure.
///
/// Kind: cap; a power of two, rounded down.
pub const DEFAULT_MAX_CONCURRENT_SPAWNS: usize = 8;

/// Process-wide worker count shared by all dispatch calls in this crate.
///
/// GTK apps usually have one main loop, so a process-wide cap is simpler and
/// more predictable than per-widget pools. Tests exercise the pure acquisition
/// helper with caller-owned counters to avoid relying on global state.
static ACTIVE_THREADS: AtomicUsize = AtomicUsize::new(0);
static NEXT_TASK_ID: AtomicU64 = AtomicU64::new(1);

type PendingTask = Box<dyn FnOnce(SlotGuard) + Send + 'static>;
type SlabEntry = Box<dyn FnOnce(Option<Box<dyn Any + Send>>) + 'static>;

/// The value of [`completion_priority`]: `GDK_PRIORITY_REDRAW + 4`.
///
/// `GDK_PRIORITY_REDRAW` is `G_PRIORITY_HIGH_IDLE + 20` (120); GTK's private
/// `GTK_TEXT_VIEW_PRIORITY_VALIDATE` is `GDK_PRIORITY_REDRAW + 5` (125).
/// Spelled out because this crate depends on GLib only.
const COMPLETION_PRIORITY_VALUE: i32 = 124;

/// The GLib priority completions are delivered at.
///
/// It is `GDK_PRIORITY_REDRAW + 4`, one step above `GtkTextView`'s incremental
/// validation idle (`GTK_TEXT_VIEW_PRIORITY_VALIDATE`, `GDK_PRIORITY_REDRAW +
/// 5`). That idle is ready again after every 2000 px batch until the whole
/// buffer is laid out, on screen or not, so a source below it — such as a
/// `G_PRIORITY_DEFAULT_IDLE` idle — waits for the whole backlog, seconds for a
/// large document (GTK axiom ledger A80). Above it, a completion runs before
/// the next batch.
///
/// It is still below the frame clock's paint (`GDK_PRIORITY_REDRAW`), GTK's
/// resize (`GTK_PRIORITY_RESIZE`), the text view's on-screen validation and
/// input events (`G_PRIORITY_DEFAULT`), so a completion never delays a frame
/// or an event. The delivery source runs **one completion per dispatch**: GLib
/// dispatches every ready source of the top priority in one iteration, and
/// one source keeps the main loop's priority check between two completions.
///
/// The worker cap does **not** bound how long the source stays ready: a FIFO
/// deeper than [`DEFAULT_MAX_CONCURRENT_SPAWNS`], or a completion that spawns
/// its successor, refills the queue as fast as it drains. So the source
/// **ages**: after eight consecutive completions, or 16 ms of continuous
/// occupancy, whichever comes first, it detaches and lets the main loop
/// reach `G_PRIORITY_DEFAULT_IDLE` once before it returns at this priority.
/// A source between the two that is ready after every dispatch (the
/// validation idle over a large backlog) keeps the loop from getting there;
/// the yield then ends after 16 ms instead, so that source runs for at most
/// that long before completions resume. Lower-priority work therefore waits
/// for at most eight completions or 16 ms of them, then gets the loop.
///
/// GLib dispatches only the top ready priority, so a `DEFAULT_IDLE` source
/// waits behind a validation backlog whatever this crate does; the yield
/// gives each lower priority the loop whenever the loop would reach it
/// without completions.
///
/// A completion callback is application code that now runs ahead of text
/// validation and default-idle work: keep each one within the application's
/// per-dispatch budget, and move larger work into bounded continuations. A
/// completion must not iterate the main loop waiting for another completion:
/// GLib does not re-dispatch the delivery source while it is dispatching.
///
/// An application can schedule its own hand-offs between bounded stages (an
/// admission drain, a permit release) at this priority for the same reason.
#[must_use]
pub fn completion_priority() -> glib::Priority {
    glib::Priority::from(COMPLETION_PRIORITY_VALUE)
}

/// Completions the delivery source runs back to back before it yields.
///
/// The worker cap bounds how many *finished* results exist at once, not how
/// long the source stays ready: a FIFO deeper than the cap, or a completion
/// that spawns its successor, refills the queue as fast as it drains, so
/// without a yield the source would hold every lower priority back for the
/// whole chain. After this many consecutive completions (or
/// [`COMPLETION_RUN_BUDGET`] of them, whichever comes first) the source
/// detaches and lets the main loop reach lower priorities once.
///
/// Kind: cap; a power of two, rounded down.
const COMPLETIONS_BEFORE_YIELD: usize = 8;

/// Longest continuous occupancy of one run of completions before the source
/// yields: one `B_settle` (16 ms), the per-dispatch budget LushText holds its
/// main loop to.
const COMPLETION_RUN_BUDGET: Duration = Duration::from_millis(16);

/// Longest a yield waits for the main loop to reach `G_PRIORITY_DEFAULT_IDLE`
/// before the source returns at [`completion_priority`] anyway. A source
/// between the two that is ready again after every dispatch — `GtkTextView`'s
/// validation idle over a large backlog (ledger A80) — would otherwise keep a
/// yield at `DEFAULT_IDLE` waiting for its whole backlog, which is the wait
/// this crate's priority exists to avoid.
const YIELD_DEADLINE: Duration = Duration::from_millis(16);

/// Install `observer`, called on the GTK thread after every completion with
/// the completion's start and end in `glib::monotonic_time()` microseconds.
///
/// For measurement builds (the `completion-observer` feature): it lets an
/// application attribute a long main-loop dispatch to the completion inside
/// it. The first observer installed stays; a later call returns `false`.
#[cfg(feature = "completion-observer")]
pub fn set_completion_observer(observer: fn(start_us: i64, end_us: i64)) -> bool {
    observer::OBSERVER.set(observer).is_ok()
}

#[cfg(feature = "completion-observer")]
mod observer {
    use std::sync::OnceLock;

    pub(super) static OBSERVER: OnceLock<fn(i64, i64)> = OnceLock::new();

    pub(super) fn report(start_us: i64, end_us: i64) {
        if let Some(observer) = OBSERVER.get() {
            observer(start_us, end_us);
        }
    }
}

/// One finished (or panicked) worker's result, ready for its GTK-thread slab dispatch.
struct CompletedTask {
    id: u64,
    slot_guard: SlotGuard,
    payload: Option<Box<dyn Any + Send>>,
}

/// Finished results waiting for the delivery source, in finishing order.
struct CompletionLane {
    queue: VecDeque<CompletedTask>,
    /// Whether a delivery source is attached to the main context. Read and
    /// written under the lane's lock, so a worker arms exactly one source.
    armed: bool,
}

static COMPLETIONS: Mutex<CompletionLane> = Mutex::new(CompletionLane {
    queue: VecDeque::new(),
    armed: false,
});

fn lock_completions() -> std::sync::MutexGuard<'static, CompletionLane> {
    COMPLETIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Queue `completed` for the main loop, arming the delivery source if none
/// is attached. Called from worker threads.
fn deliver(completed: CompletedTask) {
    let arm = {
        let mut lane = lock_completions();
        lane.queue.push_back(completed);
        !std::mem::replace(&mut lane.armed, true)
    };
    if arm {
        glib::idle_add_full(completion_priority(), deliver_one_completion);
    }
}

/// Active run of back-to-back completions: how many ran, when the
/// first started, and when the last finished. Main-thread only, like the
/// delivery source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveCompletionRun {
    delivered: usize,
    started: Instant,
    last_delivered_at: Instant,
}

thread_local! {
    static COMPLETION_RUN: Cell<Option<ActiveCompletionRun>> = const { Cell::new(None) };
    /// Main-thread slab holding non-`Send` `(state, then)` closures keyed by task id.
    ///
    /// Wrapped in `ManuallyDrop` so still-in-flight entries whose workers outlive
    /// `main()` are not dropped during `__call_tls_dtors`: GTK objects and
    /// `MainContext` guards inside `state`/`then` can access sibling TLS slots
    /// on drop, which panics with `AccessError` and aborts in a TLS destructor.
    static COMPLETION_SLAB: std::mem::ManuallyDrop<RefCell<HashMap<u64, SlabEntry>>> =
        std::mem::ManuallyDrop::new(RefCell::new(HashMap::new()));
    /// The two sources of a pending yield: the `DEFAULT_IDLE` hop and the
    /// [`YIELD_DEADLINE`] fallback. Whichever runs first removes the other.
    static YIELD_SOURCES: RefCell<Option<(glib::SourceId, glib::SourceId)>> =
        const { RefCell::new(None) };
}

fn insert_slab_entry(id: u64, entry: SlabEntry) {
    COMPLETION_SLAB.with(|slab| slab.borrow_mut().insert(id, entry));
}

fn take_slab_entry(id: u64) -> SlabEntry {
    COMPLETION_SLAB
        .with(|slab| slab.borrow_mut().remove(&id))
        .unwrap_or_else(|| {
            panic!(
                "gtk-lush-tasks: completion {id} missing from main-thread slab \
                 (spawn_blocking_then must be called on the GTK main thread)"
            )
        })
}

/// Ensure `COMPLETIONS.armed` is reset or re-armed if `run_completion` unwinds.
struct CompletionUnwindGuard {
    disarmed_normally: bool,
}

impl Drop for CompletionUnwindGuard {
    fn drop(&mut self) {
        if !self.disarmed_normally {
            let rearm = {
                let mut lane = lock_completions();
                if lane.queue.is_empty() {
                    lane.armed = false;
                    false
                } else {
                    lane.armed = true;
                    true
                }
            };
            if rearm {
                glib::idle_add_full(completion_priority(), deliver_one_completion);
            }
        }
    }
}

/// The delivery source's dispatch: run the oldest completion, then stay
/// attached while more are waiting, or yield once the run has aged.
fn deliver_one_completion() -> glib::ControlFlow {
    let mut run = COMPLETION_RUN
        .get()
        .filter(|active| active.last_delivered_at.elapsed() < COMPLETION_RUN_BUDGET);
    let next = {
        let mut lane = lock_completions();
        if lane.queue.is_empty() {
            lane.armed = false;
            COMPLETION_RUN.set(run);
            return glib::ControlFlow::Break;
        }
        if run.is_some_and(|active| {
            active.delivered >= COMPLETIONS_BEFORE_YIELD
                || active.started.elapsed() >= COMPLETION_RUN_BUDGET
        }) {
            // Aged across a momentary empty queue: leave `lane.armed = true` and
            // the waiting item in the queue, yield once, and resume fresh.
            COMPLETION_RUN.set(None);
            drop(lane);
            yield_to_lower_priorities();
            return glib::ControlFlow::Break;
        }
        lane.queue.pop_front()
    };
    let Some(completed) = next else {
        COMPLETION_RUN.set(run);
        return glib::ControlFlow::Break;
    };
    let mut unwind_guard = CompletionUnwindGuard {
        disarmed_normally: false,
    };
    let now = Instant::now();
    let active = run.get_or_insert(ActiveCompletionRun {
        delivered: 0,
        started: now,
        last_delivered_at: now,
    });
    run_completion(completed);
    active.delivered += 1;
    active.last_delivered_at = Instant::now();
    let started = active.started;
    let delivered = active.delivered;
    let mut lane = lock_completions();
    if lane.queue.is_empty() {
        lane.armed = false;
        unwind_guard.disarmed_normally = true;
        COMPLETION_RUN.set(run);
        return glib::ControlFlow::Break;
    }
    drop(lane);
    if delivered >= COMPLETIONS_BEFORE_YIELD || started.elapsed() >= COMPLETION_RUN_BUDGET {
        // Aged: detach (the lane stays `armed`, so workers do not attach a
        // second source) and come back after the main loop has reached lower
        // priorities once, or after the deadline.
        unwind_guard.disarmed_normally = true;
        COMPLETION_RUN.set(None);
        yield_to_lower_priorities();
        return glib::ControlFlow::Break;
    }
    unwind_guard.disarmed_normally = true;
    COMPLETION_RUN.set(run);
    glib::ControlFlow::Continue
}

fn execute_completed(completed: CompletedTask) {
    let _slot_guard = completed.slot_guard;
    let entry = take_slab_entry(completed.id);
    entry(completed.payload);
}

/// Run one completion, reporting its span to the observer when the
/// `completion-observer` feature installed one.
fn run_completion(completed: CompletedTask) {
    #[cfg(feature = "completion-observer")]
    {
        let started_us = glib::monotonic_time();
        execute_completed(completed);
        observer::report(started_us, glib::monotonic_time());
    }
    #[cfg(not(feature = "completion-observer"))]
    execute_completed(completed);
}

/// Detach for one main-loop pass: a `G_PRIORITY_DEFAULT_IDLE` hop, which runs
/// in the first iteration that reaches that priority, and a
/// [`YIELD_DEADLINE`] timeout at [`completion_priority`] for when a source in
/// between never lets the loop get there. The first to run re-attaches the
/// delivery source and removes the other.
fn yield_to_lower_priorities() {
    let hop = glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, || {
        resume_after_yield(YieldEnd::Hop);
        glib::ControlFlow::Break
    });
    let deadline = glib::timeout_add_local_full(YIELD_DEADLINE, completion_priority(), || {
        resume_after_yield(YieldEnd::Deadline);
        glib::ControlFlow::Break
    });
    YIELD_SOURCES.set(Some((hop, deadline)));
}

/// Which of a yield's two sources ended it.
#[derive(Clone, Copy)]
enum YieldEnd {
    Hop,
    Deadline,
}

/// End a yield from inside one of its two sources: remove the other (the one
/// running returns `Break`, which removes it) and re-attach the delivery
/// source at [`completion_priority`].
fn resume_after_yield(end: YieldEnd) {
    let Some((hop, deadline)) = YIELD_SOURCES.take() else {
        return;
    };
    match end {
        YieldEnd::Hop => deadline.remove(),
        YieldEnd::Deadline => hop.remove(),
    }
    glib::idle_add_local_full(completion_priority(), deliver_one_completion);
}

/// FIFO of `Send` work waiting for a worker slot.
///
/// Non-`Send` `(state, then)` closures stay on the main thread in
/// [`COMPLETION_SLAB`], so queued work descriptors only carry the task id and
/// `Send` work closure. Slot release coalesces a wakeup at
/// [`completion_priority`] via [`WAKE_ARMED`].
static PENDING_TASKS: Mutex<VecDeque<PendingTask>> = Mutex::new(VecDeque::new());
static PENDING_COUNT: AtomicUsize = AtomicUsize::new(0);
static WAKE_ARMED: AtomicBool = AtomicBool::new(false);

fn lock_pending_tasks() -> std::sync::MutexGuard<'static, VecDeque<PendingTask>> {
    PENDING_TASKS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Return the number of currently active background workers.
#[must_use]
pub fn active_worker_count() -> usize {
    ACTIVE_THREADS.load(Ordering::Acquire)
}

fn try_acquire_slot() -> Option<SlotGuard> {
    try_acquire_slot_with(&ACTIVE_THREADS, DEFAULT_MAX_CONCURRENT_SPAWNS).then(|| SlotGuard)
}

fn try_acquire_slot_with(counter: &AtomicUsize, limit: usize) -> bool {
    counter
        .try_update(Ordering::AcqRel, Ordering::Relaxed, |active| {
            (active < limit).then_some(active + 1)
        })
        .is_ok()
}

fn release_slot_count() {
    ACTIVE_THREADS.fetch_sub(1, Ordering::SeqCst);
}

fn arm_pending_wake() {
    if WAKE_ARMED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        glib::idle_add_full(completion_priority(), drain_pending_tasks_source);
    }
}

fn release_slot_and_wake_queue() {
    release_slot_count();
    if PENDING_COUNT.load(Ordering::SeqCst) > 0 {
        arm_pending_wake();
    }
}

/// RAII worker-slot release guard.
///
/// Acquired before spawning the worker thread so spawn failures release the
/// slot immediately. Inside the worker, [`WorkCleanup`] holds it and transfers
/// it back to the main loop on both normal completion and panic unwinding, so
/// slots stay accounted for until the main loop releases/consumes the entry.
struct SlotGuard;

impl Drop for SlotGuard {
    fn drop(&mut self) {
        release_slot_and_wake_queue();
    }
}

/// Worker-thread guard ensuring a panicking `work()` delivers `(id, slot_guard, None)`
/// back to the main loop instead of dropping non-`Send` state off-thread.
struct WorkCleanup {
    id: u64,
    slot_guard: Option<SlotGuard>,
}

impl Drop for WorkCleanup {
    fn drop(&mut self) {
        if let Some(slot_guard) = self.slot_guard.take() {
            deliver(CompletedTask {
                id: self.id,
                slot_guard,
                payload: None,
            });
        }
    }
}

fn enqueue_pending_task(task: PendingTask) {
    {
        let mut queue = lock_pending_tasks();
        queue.push_back(task);
    }
    PENDING_COUNT.fetch_add(1, Ordering::SeqCst);
    if ACTIVE_THREADS.load(Ordering::SeqCst) < DEFAULT_MAX_CONCURRENT_SPAWNS {
        arm_pending_wake();
    }
}

fn drain_pending_tasks_source() -> glib::ControlFlow {
    WAKE_ARMED.store(false, Ordering::SeqCst);
    drain_pending_tasks();
    if PENDING_COUNT.load(Ordering::SeqCst) > 0
        && ACTIVE_THREADS.load(Ordering::SeqCst) < DEFAULT_MAX_CONCURRENT_SPAWNS
    {
        arm_pending_wake();
    }
    glib::ControlFlow::Break
}

fn pop_pending_task() -> Option<PendingTask> {
    let task = lock_pending_tasks().pop_front();
    if task.is_some() {
        PENDING_COUNT.fetch_sub(1, Ordering::SeqCst);
    }
    task
}

fn requeue_pending_task(task: PendingTask) {
    lock_pending_tasks().push_front(task);
    PENDING_COUNT.fetch_add(1, Ordering::SeqCst);
}

fn drain_pending_tasks() {
    while let Some(task) = pop_pending_task() {
        if let Some(slot_guard) = try_acquire_slot() {
            task(slot_guard);
        } else {
            requeue_pending_task(task);
            break;
        }
    }
}

fn start_worker<T, W>(slot_guard: SlotGuard, id: u64, work: W)
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
{
    let spawn_result = std::thread::Builder::new().spawn(move || {
        let mut cleanup = WorkCleanup {
            id,
            slot_guard: Some(slot_guard),
        };
        let result = work();
        if let Some(slot_guard) = cleanup.slot_guard.take() {
            deliver(CompletedTask {
                id,
                slot_guard,
                payload: Some(Box::new(result)),
            });
        }
    });
    if let Err(err) = spawn_result {
        COMPLETION_SLAB.with(|slab| slab.borrow_mut().remove(&id));
        panic!("gtk-lush-tasks: failed to spawn worker thread: {err}");
    }
}

/// Run blocking work on a background thread and deliver its result on GLib's main loop.
///
/// `state` and `then` stay on the calling GTK thread inside a thread-local slab
/// and are never moved onto or dropped on the worker thread. If `work` panics,
/// the worker still returns the slot guard to the main loop so `state` and
/// `then` drop cleanly on the GTK thread without aborting the process.
///
/// If all worker slots are busy, the work waits in a FIFO and is started from
/// a coalesced [`completion_priority`] idle when an active result has been
/// consumed by the GLib main loop.
///
/// The result is delivered at [`completion_priority`], one completion per
/// main-loop dispatch, in the order the workers finished; the delivery source
/// yields to lower priorities after eight completions in a row or 16 ms of
/// them (see [`completion_priority`]).
///
/// # Panics
///
/// Panics if spawning the worker thread fails, or on delivery if called from a
/// non-main thread (whose task entry does not exist in the main thread's
/// completion slab).
pub fn spawn_blocking_then<S, T, W, F>(state: S, work: W, then: F)
where
    S: 'static,
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    F: FnOnce(S, T) + 'static,
{
    let id = NEXT_TASK_ID.fetch_add(1, Ordering::Relaxed);
    insert_slab_entry(
        id,
        Box::new(move |payload| {
            if let Some(boxed) = payload {
                let result = *boxed
                    .downcast::<T>()
                    .expect("gtk-lush-tasks: completion payload type mismatch");
                then(state, result);
            }
        }),
    );
    if let Some(slot_guard) = try_acquire_slot() {
        start_worker(slot_guard, id, work);
    } else {
        enqueue_pending_task(Box::new(move |slot_guard| {
            start_worker(slot_guard, id, work);
        }));
    }
}

/// Run blocking work and call back only if the target object is still alive.
///
/// This helper is for ordinary widget/object lifetime checks. It does not
/// replace application freshness rules: a live widget may still be showing a
/// different tab, path, search, or generation by the time the work completes.
pub fn spawn_blocking_then_weak<S, T, W, F>(target: &S, work: W, then: F)
where
    S: IsA<Object> + Clone + 'static,
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    F: FnOnce(S, T) + 'static,
{
    let target_weak = target.downgrade();
    spawn_blocking_then(target_weak, work, move |target_weak, result| {
        let Some(target) = target_weak.upgrade() else {
            return;
        };
        then(target, result);
    });
}

/// Opaque generation token captured before asynchronous work starts.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FreshnessToken(u64);

impl FreshnessToken {
    /// Create a token from an application-owned generation number.
    #[must_use]
    pub const fn new(generation: u64) -> Self {
        Self(generation)
    }

    /// Return the application generation represented by this token.
    #[must_use]
    pub const fn generation(self) -> u64 {
        self.0
    }

    /// Return whether this token still matches the current token.
    #[must_use]
    pub const fn is_current(self, current: Self) -> bool {
        self.0 == current.0
    }

    /// Wrap a value as fresh only when this token matches `current`.
    ///
    /// The caller chooses what the generation means. This helper only makes the
    /// check explicit and keeps stale values from being silently applied.
    ///
    /// # Errors
    ///
    /// Returns `Stale<T>` with the original value when this token does not
    /// match the caller-provided current token.
    pub fn accept<T>(self, current: Self, value: T) -> Result<Fresh<T>, Stale<T>> {
        if self.is_current(current) {
            Ok(Fresh { token: self, value })
        } else {
            Err(Stale {
                requested: self,
                current,
                value,
            })
        }
    }
}

/// A value that passed a caller-owned freshness check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fresh<T> {
    token: FreshnessToken,
    value: T,
}

impl<T> Fresh<T> {
    /// Return the token that accepted this value.
    #[must_use]
    pub const fn token(&self) -> FreshnessToken {
        self.token
    }

    /// Borrow the accepted value.
    #[must_use]
    pub const fn value(&self) -> &T {
        &self.value
    }

    /// Consume the wrapper and return the accepted value.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.value
    }
}

/// A value rejected by a caller-owned freshness check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stale<T> {
    requested: FreshnessToken,
    current: FreshnessToken,
    value: T,
}

impl<T> Stale<T> {
    /// Return the token captured when the asynchronous work was requested.
    #[must_use]
    pub const fn requested(&self) -> FreshnessToken {
        self.requested
    }

    /// Return the token that was current when the result was checked.
    #[must_use]
    pub const fn current(&self) -> FreshnessToken {
        self.current
    }

    /// Borrow the rejected value.
    #[must_use]
    pub const fn value(&self) -> &T {
        &self.value
    }

    /// Consume the wrapper and return the rejected value.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.value
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::panic;
    use std::rc::Rc;
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    static ACTIVE_THREADS_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn lock_counter() -> std::sync::MutexGuard<'static, ()> {
        ACTIVE_THREADS_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn pump_until<T>(receiver: &mpsc::Receiver<T>, timeout: Duration) -> Option<T> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            if let Ok(result) = receiver.try_recv() {
                return Some(result);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    fn clear_pending_tasks() {
        lock_pending_tasks().clear();
        PENDING_COUNT.store(0, Ordering::SeqCst);
        WAKE_ARMED.store(false, Ordering::SeqCst);
        COMPLETION_RUN.set(None);
        COMPLETION_SLAB.with(|slab| slab.borrow_mut().clear());
        if let Some((hop, deadline)) = YIELD_SOURCES.take() {
            hop.remove();
            deadline.remove();
        }
        let mut lane = lock_completions();
        lane.queue.clear();
        lane.armed = false;
    }

    fn pending_task_count() -> usize {
        lock_pending_tasks().len()
    }

    #[test]
    fn slot_guard_releases_slot_on_panic() {
        let _counter_guard = lock_counter();
        ACTIVE_THREADS.store(1, Ordering::Relaxed);

        let result = panic::catch_unwind(|| {
            let _slot_guard = SlotGuard;
            panic!("boom");
        });

        assert!(result.is_err());
        assert_eq!(ACTIVE_THREADS.load(Ordering::Relaxed), 0);
        clear_pending_tasks();
    }

    #[test]
    fn slot_limit_saturates_and_releases() {
        let counter = AtomicUsize::new(0);

        for expected in 1..=DEFAULT_MAX_CONCURRENT_SPAWNS {
            assert!(try_acquire_slot_with(
                &counter,
                DEFAULT_MAX_CONCURRENT_SPAWNS
            ));
            assert_eq!(counter.load(Ordering::Relaxed), expected);
        }

        assert!(!try_acquire_slot_with(
            &counter,
            DEFAULT_MAX_CONCURRENT_SPAWNS
        ));
        assert_eq!(
            counter.load(Ordering::Relaxed),
            DEFAULT_MAX_CONCURRENT_SPAWNS
        );
    }

    #[test]
    fn spawn_blocking_then_holds_slot_until_callback_consumes_result() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();

        spawn_blocking_then(
            (),
            || 42,
            move |(), result| {
                let _ = sender.send(result);
            },
        );

        std::thread::sleep(Duration::from_millis(75));
        assert_eq!(
            ACTIVE_THREADS.load(Ordering::Relaxed),
            1,
            "completed work should keep its slot until the main loop consumes the result"
        );
        assert_eq!(pump_until(&receiver, Duration::from_secs(1)), Some(42));
        assert_eq!(ACTIVE_THREADS.load(Ordering::Relaxed), 0);
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
    }

    #[test]
    fn saturated_work_waits_in_fifo_until_a_slot_releases() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(DEFAULT_MAX_CONCURRENT_SPAWNS, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();

        spawn_blocking_then(
            (),
            || 7,
            move |(), result| {
                let _ = sender.send(result);
            },
        );

        assert_eq!(pending_task_count(), 1);
        ACTIVE_THREADS.store(DEFAULT_MAX_CONCURRENT_SPAWNS - 1, Ordering::Relaxed);
        drain_pending_tasks();

        assert_eq!(pending_task_count(), 0);
        assert_eq!(pump_until(&receiver, Duration::from_secs(1)), Some(7));
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[test]
    fn weak_target_completion_is_skipped_after_drop() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        let target = Object::new::<Object>();
        let (sender, receiver) = mpsc::channel();

        spawn_blocking_then_weak(
            &target,
            || 9,
            move |_, result| {
                let _ = sender.send(result);
            },
        );
        drop(target);

        assert_eq!(pump_until(&receiver, Duration::from_millis(200)), None);
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[test]
    fn freshness_token_accepts_only_current_generation() {
        let requested = FreshnessToken::new(3);
        let current = FreshnessToken::new(4);

        let stale = requested
            .accept(current, "value")
            .expect_err("different generations are stale");
        assert_eq!(stale.requested(), requested);
        assert_eq!(stale.current(), current);
        assert_eq!(stale.into_inner(), "value");

        let fresh = current
            .accept(current, "new")
            .expect("same generation is fresh");
        assert_eq!(fresh.token(), current);
        assert_eq!(fresh.into_inner(), "new");
    }

    /// Run `iterations` non-blocking iterations of the default main context.
    fn iterate(iterations: usize) {
        for _ in 0..iterations {
            if !glib::MainContext::default().iteration(false) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// A stand-in for `GtkTextView`'s incremental validation idle: a source
    /// at `GDK_PRIORITY_REDRAW + 5` (125) that is ready again after each of
    /// `batches` dispatches (ledger A80). Returns how many batches ran.
    fn validation_backlog(batches: u32) -> Rc<Cell<u32>> {
        let ran = Rc::new(Cell::new(0));
        let counter = Rc::clone(&ran);
        glib::idle_add_local_full(glib::Priority::from(VALIDATE_PRIORITY), move || {
            counter.set(counter.get() + 1);
            std::thread::sleep(Duration::from_millis(1));
            if counter.get() < batches {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
        ran
    }

    /// `GTK_TEXT_VIEW_PRIORITY_VALIDATE` (private to `gtktextview.c`).
    const VALIDATE_PRIORITY: i32 = 125;
    /// Batches the stand-in validation backlog runs.
    const BACKLOG_BATCHES: u32 = 256;

    #[test]
    fn completion_is_delivered_while_validation_is_pending() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        let (worker_done, worker_finished) = mpsc::channel();
        spawn_blocking_then(
            (),
            move || {
                let _ = worker_done.send(());
                5
            },
            move |(), result| {
                let _ = sender.send(result);
            },
        );
        worker_finished
            .recv_timeout(Duration::from_secs(1))
            .expect("the worker ran");
        // Give the worker's delivery time to reach the main context.
        std::thread::sleep(Duration::from_millis(16));
        let batches = validation_backlog(BACKLOG_BATCHES);
        let mut delivered_after = None;
        for _ in 0..BACKLOG_BATCHES * 2 {
            if !glib::MainContext::default().iteration(false) {
                std::thread::sleep(Duration::from_millis(1));
            }
            if receiver.try_recv().is_ok() {
                delivered_after = Some(batches.get());
                break;
            }
        }
        iterate(BACKLOG_BATCHES as usize * 2);
        let delivered_after = delivered_after.expect("the completion was delivered");
        assert!(
            delivered_after <= 1,
            "the completion waited for {delivered_after} of {BACKLOG_BATCHES} validation batches"
        );
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[test]
    fn one_completion_is_delivered_per_dispatch() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        let delivered = Rc::new(Cell::new(0u32));
        let (worker_done, worker_finished) = mpsc::channel();
        for _ in 0..2 {
            let delivered = Rc::clone(&delivered);
            let worker_done = worker_done.clone();
            spawn_blocking_then(
                (),
                move || {
                    let _ = worker_done.send(());
                },
                move |(), ()| delivered.set(delivered.get() + 1),
            );
        }
        for _ in 0..2 {
            worker_finished
                .recv_timeout(Duration::from_secs(1))
                .expect("both workers ran");
        }
        std::thread::sleep(Duration::from_millis(16));
        assert!(glib::MainContext::default().iteration(false));
        assert_eq!(delivered.get(), 1, "one dispatch delivers one completion");
        assert!(glib::MainContext::default().iteration(false));
        assert_eq!(delivered.get(), 2);
        iterate(4);
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    /// Tasks in the chain the aging tests run: far deeper than the worker cap.
    const CHAIN_TASKS: usize = 64;

    /// What an always-ready source at `priority` observed while a chain of
    /// [`CHAIN_TASKS`] quick tasks completed: how many of its dispatches ran
    /// during the chain, and the longest run of completions delivered with no
    /// dispatch of it in between. Each worker sleeps 300 µs and each
    /// completion busy-waits 2 ms, so a finished result is always waiting and
    /// the delivery source never runs dry on its own (the reviewer's
    /// `starve-experiment.rs`).
    fn chain_beside_always_ready(priority: glib::Priority) -> (u32, usize) {
        let done = Rc::new(Cell::new(0usize));
        let dispatches = Rc::new(Cell::new(0u32));
        let run = Rc::new(Cell::new(0usize));
        let longest_run = Rc::new(Cell::new(0usize));
        {
            let (done, dispatches, run) =
                (Rc::clone(&done), Rc::clone(&dispatches), Rc::clone(&run));
            glib::idle_add_local_full(priority, move || {
                if done.get() >= CHAIN_TASKS {
                    return glib::ControlFlow::Break;
                }
                if done.get() > 0 {
                    dispatches.set(dispatches.get() + 1);
                }
                run.set(0);
                glib::ControlFlow::Continue
            });
        }
        for _ in 0..CHAIN_TASKS {
            let (done, run, longest_run) =
                (Rc::clone(&done), Rc::clone(&run), Rc::clone(&longest_run));
            spawn_blocking_then(
                (),
                || std::thread::sleep(Duration::from_micros(300)),
                move |(), ()| {
                    done.set(done.get() + 1);
                    run.set(run.get() + 1);
                    longest_run.set(longest_run.get().max(run.get()));
                    let started = Instant::now();
                    while started.elapsed() < Duration::from_millis(2) {}
                },
            );
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while done.get() < CHAIN_TASKS && Instant::now() < deadline {
            if !glib::MainContext::default().iteration(false) {
                std::thread::sleep(Duration::from_micros(100));
            }
        }
        assert_eq!(
            done.get(),
            CHAIN_TASKS,
            "the chain completed beside an always-ready source at {priority:?}"
        );
        iterate(8);
        (dispatches.get(), longest_run.get())
    }

    #[test]
    fn a_completion_chain_yields_to_an_always_ready_validation_idle() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        let (batches, longest_run) =
            chain_beside_always_ready(glib::Priority::from(VALIDATE_PRIORITY));
        assert!(
            batches > 0,
            "validation ran no batch during a {CHAIN_TASKS}-task chain"
        );
        assert!(
            longest_run <= COMPLETIONS_BEFORE_YIELD,
            "{longest_run} completions ran with no validation batch in between"
        );
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[cfg(feature = "completion-observer")]
    type ObserverHook = fn(i64, i64);
    #[cfg(feature = "completion-observer")]
    static TEST_OBSERVER_CLAIMED: AtomicBool = AtomicBool::new(false);
    #[cfg(feature = "completion-observer")]
    static TEST_OBSERVER_HOOK: Mutex<Option<ObserverHook>> = Mutex::new(None);
    #[cfg(feature = "completion-observer")]
    fn shared_test_observer(start_us: i64, end_us: i64) {
        if let Some(hook) = *TEST_OBSERVER_HOOK
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            hook(start_us, end_us);
        }
    }
    #[cfg(feature = "completion-observer")]
    fn install_test_observer(hook: fn(i64, i64)) {
        *TEST_OBSERVER_HOOK
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(hook);
        if !TEST_OBSERVER_CLAIMED.swap(true, Ordering::AcqRel) {
            assert!(set_completion_observer(shared_test_observer));
        }
        assert!(
            !set_completion_observer(shared_test_observer),
            "the first observer stays"
        );
    }

    #[cfg(feature = "completion-observer")]
    #[test]
    fn the_observer_reports_each_completion_span() {
        static SPANS: AtomicUsize = AtomicUsize::new(0);
        fn observe(start_us: i64, end_us: i64) {
            assert!(end_us >= start_us);
            SPANS.fetch_add(1, Ordering::Relaxed);
        }
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        install_test_observer(observe);
        let (sender, receiver) = mpsc::channel();
        spawn_blocking_then(
            (),
            || 1,
            move |(), value| {
                let _ = sender.send(value);
            },
        );
        assert_eq!(pump_until(&receiver, Duration::from_secs(1)), Some(1));
        assert!(SPANS.load(Ordering::Relaxed) >= 1);
        *TEST_OBSERVER_HOOK
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[test]
    fn a_completion_chain_yields_to_a_default_idle() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        let (dispatches, longest_run) = chain_beside_always_ready(glib::Priority::DEFAULT_IDLE);
        assert!(
            dispatches > 0,
            "a default idle ran no dispatch during a {CHAIN_TASKS}-task chain"
        );
        assert!(
            longest_run <= COMPLETIONS_BEFORE_YIELD,
            "{longest_run} completions ran with no default-idle dispatch in between"
        );
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[test]
    fn panicking_worker_releases_slot_and_cleans_up_without_aborting() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);

        let dropped_on_main = Rc::new(Cell::new(false));
        struct MainDropProbe(Rc<Cell<bool>>);
        impl Drop for MainDropProbe {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let probe = MainDropProbe(Rc::clone(&dropped_on_main));
        spawn_blocking_then(
            probe,
            || -> i32 { panic!("intentional worker panic") },
            |_, _| {},
        );
        assert!(
            !dropped_on_main.get(),
            "main-thread state must wait in the main-thread slab rather than dropping synchronously"
        );

        let (sender, receiver) = mpsc::channel();
        // Wait for the panicking worker to deliver its cleanup, then pump.
        let deadline = Instant::now() + Duration::from_secs(2);
        while !dropped_on_main.get() && Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            dropped_on_main.get(),
            "main-thread state should drop on main loop after worker panic"
        );
        assert_eq!(ACTIVE_THREADS.load(Ordering::Relaxed), 0);

        spawn_blocking_then(
            (),
            || 99,
            move |(), v| {
                let _ = sender.send(v);
            },
        );
        assert_eq!(pump_until(&receiver, Duration::from_secs(1)), Some(99));
        assert_eq!(ACTIVE_THREADS.load(Ordering::Relaxed), 0);
        clear_pending_tasks();
    }

    fn wait_until_open(gate: &(Mutex<bool>, std::sync::Condvar)) {
        let (lock, cvar) = gate;
        let guard = lock.lock().expect("test gate mutex poisoned");
        let guard = cvar
            .wait_while(guard, |open| !*open)
            .expect("test gate condvar poisoned");
        drop(guard);
    }

    fn open_gate(gate: &(Mutex<bool>, std::sync::Condvar)) {
        let (lock, cvar) = gate;
        *lock.lock().expect("test gate mutex poisoned") = true;
        cvar.notify_all();
    }

    #[test]
    fn real_saturation_drains_fifo_automatically_without_manual_counter_edits() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);

        let total = DEFAULT_MAX_CONCURRENT_SPAWNS + 4;
        let (entered_tx, entered_rx) = mpsc::channel();
        let release = std::sync::Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let (done_tx, done_rx) = mpsc::channel();

        for i in 0..total {
            let entered_tx = entered_tx.clone();
            let release = std::sync::Arc::clone(&release);
            let done_tx = done_tx.clone();
            spawn_blocking_then(
                i,
                move || {
                    if i < DEFAULT_MAX_CONCURRENT_SPAWNS {
                        let _ = entered_tx.send(i);
                        wait_until_open(&release);
                    }
                    i
                },
                move |expected, actual| {
                    assert_eq!(expected, actual);
                    let _ = done_tx.send(actual);
                },
            );
        }

        for _ in 0..DEFAULT_MAX_CONCURRENT_SPAWNS {
            entered_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("first 8 workers should start concurrently");
        }
        assert_eq!(active_worker_count(), DEFAULT_MAX_CONCURRENT_SPAWNS);
        assert_eq!(pending_task_count(), 4);

        open_gate(&release);

        let mut completed = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while completed.len() < total && Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            while let Ok(v) = done_rx.try_recv() {
                completed.push(v);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(completed.len(), total);
        assert_eq!(pending_task_count(), 0);
        assert_eq!(active_worker_count(), 0);
        clear_pending_tasks();
    }

    #[cfg(feature = "completion-observer")]
    #[test]
    fn observer_span_does_not_enclose_queued_task_spawns() {
        static PENDING_AT_OBSERVER: AtomicUsize = AtomicUsize::new(usize::MAX);
        fn record_pending(_start_us: i64, _end_us: i64) {
            PENDING_AT_OBSERVER.store(pending_task_count(), Ordering::SeqCst);
        }

        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        install_test_observer(record_pending);
        PENDING_AT_OBSERVER.store(usize::MAX, Ordering::SeqCst);

        let (entered_tx, entered_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let gate0 = std::sync::Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let rest_gate = std::sync::Arc::new((Mutex::new(false), std::sync::Condvar::new()));

        for i in 0..DEFAULT_MAX_CONCURRENT_SPAWNS {
            let entered_tx = entered_tx.clone();
            let gate = if i == 0 {
                std::sync::Arc::clone(&gate0)
            } else {
                std::sync::Arc::clone(&rest_gate)
            };
            let done_tx = done_tx.clone();
            spawn_blocking_then(
                (),
                move || {
                    let _ = entered_tx.send(());
                    wait_until_open(&gate);
                    i
                },
                move |(), v| {
                    let _ = done_tx.send(v);
                },
            );
        }
        for _ in 0..DEFAULT_MAX_CONCURRENT_SPAWNS {
            entered_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("worker should enter gate");
        }
        // Saturate with one queued task.
        spawn_blocking_then(
            (),
            || 999,
            move |(), v| {
                let _ = done_tx.send(v);
            },
        );
        assert_eq!(pending_task_count(), 1);

        // Release worker 0 and pump until worker 0's completion is delivered.
        open_gate(&gate0);
        assert_eq!(pump_until(&done_rx, Duration::from_secs(2)), Some(0));
        // Inside worker 0's completion-observer span, the queued task must NOT
        // have been popped/spawned inline yet.
        assert_eq!(
            PENDING_AT_OBSERVER.load(Ordering::SeqCst),
            1,
            "drain_pending_tasks must not run inline inside run_completion observer span"
        );

        // Release remaining workers and drain everything.
        open_gate(&rest_gate);
        let mut received = 1;
        let deadline = Instant::now() + Duration::from_secs(2);
        while received < DEFAULT_MAX_CONCURRENT_SPAWNS + 1 && Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            while done_rx.try_recv().is_ok() {
                received += 1;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(received, DEFAULT_MAX_CONCURRENT_SPAWNS + 1);
        *TEST_OBSERVER_HOOK
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
    }

    #[test]
    fn self_chaining_completions_yield_to_lower_priorities() {
        const SELF_CHAIN_TASKS: usize = 32;
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);

        let done = Rc::new(Cell::new(0usize));
        let dispatches = Rc::new(Cell::new(0u32));
        let run = Rc::new(Cell::new(0usize));
        let longest_run = Rc::new(Cell::new(0usize));
        {
            let (done, dispatches, run) =
                (Rc::clone(&done), Rc::clone(&dispatches), Rc::clone(&run));
            glib::idle_add_local_full(glib::Priority::from(VALIDATE_PRIORITY), move || {
                if done.get() >= SELF_CHAIN_TASKS {
                    return glib::ControlFlow::Break;
                }
                if done.get() > 0 {
                    dispatches.set(dispatches.get() + 1);
                }
                run.set(0);
                glib::ControlFlow::Continue
            });
        }

        let (worker_done_tx, worker_done_rx) = mpsc::channel();
        fn spawn_next(
            remaining: usize,
            done: Rc<Cell<usize>>,
            run: Rc<Cell<usize>>,
            longest_run: Rc<Cell<usize>>,
            worker_done_tx: mpsc::Sender<()>,
        ) {
            let tx = worker_done_tx.clone();
            spawn_blocking_then(
                (),
                move || {
                    let _ = tx.send(());
                },
                move |(), ()| {
                    done.set(done.get() + 1);
                    run.set(run.get() + 1);
                    longest_run.set(longest_run.get().max(run.get()));
                    if remaining > 1 {
                        spawn_next(remaining - 1, done, run, longest_run, worker_done_tx);
                    }
                },
            );
        }

        spawn_next(
            SELF_CHAIN_TASKS,
            Rc::clone(&done),
            Rc::clone(&run),
            Rc::clone(&longest_run),
            worker_done_tx,
        );

        let deadline = Instant::now() + Duration::from_secs(10);
        while done.get() < SELF_CHAIN_TASKS && Instant::now() < deadline {
            // Wait until a completion is queued (either left queued after a
            // yield or delivered by the active chained worker) before pumping,
            // so `VALIDATE_PRIORITY` cannot run vacuously on an idle loop.
            while lock_completions().queue.is_empty() && Instant::now() < deadline {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let _ = worker_done_rx.recv_timeout(remaining.min(Duration::from_millis(10)));
                std::thread::yield_now();
            }
            if !glib::MainContext::default().iteration(false) {
                std::thread::yield_now();
            }
        }
        assert_eq!(done.get(), SELF_CHAIN_TASKS);
        iterate(8);
        assert!(
            dispatches.get() > 0,
            "validation idle ran no batch during a {SELF_CHAIN_TASKS}-task self-chain"
        );
        assert!(
            longest_run.get() <= COMPLETIONS_BEFORE_YIELD,
            "{} self-chaining completions ran with no yield",
            longest_run.get()
        );
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[test]
    fn off_main_thread_spawn_blocking_then_fails_cleanly_on_slab_miss() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        // Drain any leftover completions from earlier tests.
        {
            let mut lane = lock_completions();
            lane.queue.clear();
            lane.armed = false;
        }

        // (1) Unsaturated off-main-thread call.
        std::thread::spawn(|| {
            spawn_blocking_then((), || 1, |(), _| {});
        })
        .join()
        .expect("off-main-thread helper join failed");

        let deadline = Instant::now() + Duration::from_secs(2);
        while lock_completions().queue.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            !lock_completions().queue.is_empty(),
            "unsaturated off-main-thread work should reach delivery queue"
        );
        let err = panic::catch_unwind(|| {
            let _ = deliver_one_completion();
        })
        .expect_err("unsaturated off-main-thread delivery must panic on slab miss");
        let msg = err
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(
            msg.contains("slab"),
            "expected explicit slab-miss panic message, got: {msg}"
        );
        iterate(2);

        // (2) Saturated off-main-thread call.
        struct GateGuard<'a>(&'a (Mutex<bool>, std::sync::Condvar));
        impl Drop for GateGuard<'_> {
            fn drop(&mut self) {
                open_gate(self.0);
            }
        }

        let gate = std::sync::Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let _gate_guard = GateGuard(&gate);
        let (entered_tx, entered_rx) = mpsc::channel();
        for _ in 0..DEFAULT_MAX_CONCURRENT_SPAWNS {
            let gate = std::sync::Arc::clone(&gate);
            let entered_tx = entered_tx.clone();
            spawn_blocking_then(
                (),
                move || {
                    let _ = entered_tx.send(());
                    wait_until_open(&gate);
                },
                |(), ()| {},
            );
        }
        for _ in 0..DEFAULT_MAX_CONCURRENT_SPAWNS {
            entered_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("saturating worker should enter gate");
        }

        let saturated_gate = std::sync::Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let _saturated_gate_guard = GateGuard(&saturated_gate);
        let (sat_entered_tx, sat_entered_rx) = mpsc::channel();
        let sat_gate_clone = std::sync::Arc::clone(&saturated_gate);
        std::thread::spawn(move || {
            spawn_blocking_then(
                (),
                move || {
                    let _ = sat_entered_tx.send(());
                    wait_until_open(&sat_gate_clone);
                },
                |(), _| {},
            );
        })
        .join()
        .expect("saturated off-main-thread helper join failed");

        // Release the 8 blocking workers and pump MainContext so their completions
        // release slots and wake the queued off-main-thread task.
        open_gate(&gate);
        pump_until(&sat_entered_rx, Duration::from_secs(2))
            .expect("saturated off-main-thread task should be drained by main thread");
        // Now drain any remaining legitimate deliveries before letting the off-main-thread task finish.
        let deadline = Instant::now() + Duration::from_secs(2);
        while active_worker_count() > 1 && Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(active_worker_count(), 1);
        // Reset the 8-completion aging counter from the 8 gate workers so the
        // 9th delivery executes immediately instead of yielding first.
        COMPLETION_RUN.set(None);
        open_gate(&saturated_gate);
        let deadline = Instant::now() + Duration::from_secs(2);
        while lock_completions().queue.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            !lock_completions().queue.is_empty(),
            "saturated off-main-thread task should reach completion queue"
        );
        let err = panic::catch_unwind(|| {
            let _ = deliver_one_completion();
        })
        .expect_err("saturated off-main-thread delivery must panic on slab miss");
        let msg = err
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(
            msg.contains("slab"),
            "expected explicit slab-miss panic message, got: {msg}"
        );
        iterate(2);
        ACTIVE_THREADS.store(0, Ordering::Relaxed);
        clear_pending_tasks();
    }

    #[test]
    fn active_completion_run_ages_and_resets_when_exhausted() {
        let _counter_guard = lock_counter();
        clear_pending_tasks();
        assert_eq!(COMPLETION_RUN.get(), None);

        let now = Instant::now();
        COMPLETION_RUN.set(Some(ActiveCompletionRun {
            delivered: 8,
            started: now,
            last_delivered_at: now,
        }));
        let active = COMPLETION_RUN.get().expect("run should be active");
        assert_eq!(active.delivered, 8);
        clear_pending_tasks();
        assert_eq!(COMPLETION_RUN.get(), None);
    }
}
