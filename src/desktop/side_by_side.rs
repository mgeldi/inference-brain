//! Independent jobs run side by side on scoped threads, answered in the order of the list.
//!
//! For work that is CPU-bound and has no job wait for another: the model page's per-option prices,
//! each a rewrite and a load of the catalog text (`preview_costs`), and the two reads of one catalog
//! text that do not depend on each other (`preview::Catalog::read`). Start at [`in_order`]; how many
//! threads a count of jobs deserves is [`workers_for`]; [`both`] is the case of two different jobs.
//!
//! What a reader must not break: every thread is scoped, so it is joined before [`in_order`]
//! returns and none outlives the call (rule 6); the caller's own thread is one of the workers, so a
//! machine that cannot start another thread still answers, in series; jobs are taken off one atomic
//! counter, so the result does not depend on which thread ran which; and a helper that ended on a
//! panic costs its jobs a second run on the caller's thread, not the answer. A job that panics on
//! its own account panics there too, as the serial loop would. [`both`] keeps the same promises for
//! its two jobs. Platform neutral: `std::thread`.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The most threads one call runs, the caller's own included. Four: the work is a burst of tens of
/// milliseconds that a person waits for, measured on a 16-thread machine eight threads were no
/// quicker than four (the page's own commands run beside it), and a machine that is serving a model
/// has other uses for its cores.
pub(crate) const MAX_WORKERS: usize = 4;

/// How many threads `jobs` jobs deserve: one per job, at most the cores of this machine and
/// [`MAX_WORKERS`], and at least one. A count of one job runs where it stands.
pub(crate) fn workers_for(jobs: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    jobs.min(cores).clamp(1, MAX_WORKERS)
}

/// `run(item)` for every item of `items` on `workers` threads (the caller's among them), and what
/// they answered, in the order of the items.
pub(crate) fn in_order<I: Sync, T: Send>(
    items: &[I],
    workers: usize,
    run: impl Fn(&I) -> T + Sync,
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    // the items one thread took off the counter, each with its place in the list
    let work = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                return done;
            };
            done.push((index, run(item)));
        }
    };
    let mut answers: Vec<Option<T>> = items.iter().map(|_| None).collect();
    std::thread::scope(|scope| {
        let helpers: Vec<_> = (1..workers)
            .filter_map(|number| {
                std::thread::Builder::new()
                    .name(format!("side-by-side-{number}"))
                    .spawn_scoped(scope, work)
                    .ok()
            })
            .collect();
        let mut done = work();
        for helper in helpers {
            // best effort: a helper that ended on a panic gave nothing back; its items are run
            // again below, on this thread
            done.extend(helper.join().unwrap_or_default());
        }
        for (index, answer) in done {
            if let Some(slot) = answers.get_mut(index) {
                *slot = Some(answer);
            }
        }
    });
    items
        .iter()
        .zip(answers)
        .map(|(item, answer)| answer.unwrap_or_else(|| run(item)))
        .collect()
}

/// `first()` and `second()` side by side, and what they answered: `first` on a thread of its own and
/// `second` on the caller's. `first` is run on the caller's thread afterwards when no thread could be
/// started for it or the one that ran it panicked, as the helpers of [`in_order`] are covered, so a
/// machine that cannot start a thread answers in series.
pub(crate) fn both<A: Send, B>(first: impl Fn() -> A + Sync, second: impl FnOnce() -> B) -> (A, B) {
    std::thread::scope(|scope| {
        let helper = std::thread::Builder::new()
            .name("side-by-side-0".to_owned())
            .spawn_scoped(scope, &first)
            // best effort: a helper that does not start is the caller's own work below
            .ok();
        let second = second();
        let first = helper
            .and_then(|helper| helper.join().ok())
            .unwrap_or_else(&first);
        (first, second)
    })
}
