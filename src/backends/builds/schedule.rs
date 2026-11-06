//! The one background prober of `EngineBuilds`. A refresh is a request: it is handed over and the
//! caller goes on. A single thread reads the requests, one pass at a time, and a request that
//! arrives while a pass runs replaces any request already waiting, because the newest catalog is
//! the one worth reading. A burst of reloads therefore costs one pass in flight and at most one
//! after it, and no two passes ever probe the same engine at once.
//!
//! Two edges keep that order. A thread that cannot start leaves nothing behind: the request that
//! waited behind it is newer than the one that failed, and a later pass would read it after a
//! still newer one. A pass that panics hands what waits to a new thread, since it is the newest
//! catalog and nothing else would read it.
//!
//! The state here is a leaf lock like `EngineBuilds::cache`: held for a few statements, never
//! across a stat, a read, a probe or the start of the thread, and never together with the cache's.

use super::{EngineBuilds, Limits, ProbeCtx};
use crate::config::BackendRuntime;
use crate::platform::stdio::error_line;
use crate::sync::LockExt;
use std::io;
use std::sync::Arc;

/// What one refresh asked for: the runtimes of one catalog, and the question that tells the
/// prober whether a model serves.
pub(super) struct Request {
    pub(super) runtimes: Vec<BackendRuntime>,
    pub(super) ctx: ProbeCtx,
}

/// Whether the prober's thread is alive, and the request waiting behind its pass.
#[derive(Default)]
pub(super) struct Schedule {
    running: bool,
    waiting: Option<Request>,
}

impl Schedule {
    #[cfg(test)]
    pub(super) fn running(&self) -> bool {
        self.running
    }

    #[cfg(all(test, unix))]
    pub(super) fn waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// The thread did not start: nothing runs, and a request that arrived meanwhile is dropped
    /// with the one that failed, rather than read later behind a newer one. Says whether there
    /// was one.
    fn spawn_failed(&mut self) -> bool {
        self.running = false;
        self.waiting.take().is_some()
    }

    /// A pass panicked: the request that waits, if any, is the newest catalog and goes next, on a
    /// thread of its own while the prober stays marked as running; with none waiting the prober is
    /// idle.
    fn after_panic(&mut self) -> Option<Request> {
        let next = self.waiting.take();
        self.running = next.is_some();
        next
    }
}

/// Hands `request` to the prober and returns at once: it replaces the request waiting behind a
/// running pass, or starts the prober's thread when none runs.
pub(super) fn submit(builds: &Arc<EngineBuilds>, request: Request) {
    submit_via(builds, request, start_thread);
}

/// [`submit`], with the start of the thread as a parameter so that a test can make it fail.
fn submit_via(
    builds: &Arc<EngineBuilds>,
    request: Request,
    start: impl FnOnce(&Arc<EngineBuilds>, Request) -> io::Result<()>,
) {
    {
        let mut schedule = builds.schedule.lock_recover();
        if schedule.running {
            schedule.waiting = Some(request);
            return;
        }
        schedule.running = true;
    }
    if let Err(error) = start(builds, request) {
        let newer = builds.schedule.lock_recover().spawn_failed();
        error_line!("{}", not_started(&error, newer));
    }
}

/// Starts the prober's thread on `request`. The thread ends when a pass leaves no request
/// waiting: within one refresh budget of the last request.
fn start_thread(builds: &Arc<EngineBuilds>, request: Request) -> io::Result<()> {
    let prober = Arc::clone(builds);
    std::thread::Builder::new()
        .name("engine-builds".into())
        .spawn(move || run(&prober, request))
        .map(drop)
}

/// The line for a prober that did not start; `newer` when a catalog asked for meanwhile went with
/// it.
fn not_started(error: &io::Error, newer: bool) -> String {
    let also = if newer {
        "; the catalog asked for after it was not read either"
    } else {
        ""
    };
    format!("[inference-brain] engine builds are not read: the prober did not start: {error}{also}")
}

/// Reads `request`, then whatever arrived meanwhile, until nothing is waiting.
fn run(builds: &Arc<EngineBuilds>, mut request: Request) {
    let _unwinding = Unwinding(builds);
    loop {
        builds.refresh_runtimes(request.runtimes.iter(), &request.ctx, Limits::DEFAULT);
        let mut schedule = builds.schedule.lock_recover();
        match schedule.waiting.take() {
            Some(next) => request = next,
            None => {
                schedule.running = false;
                return;
            }
        }
    }
}

/// A pass that panics must not leave the prober marked as running, or no later refresh would be
/// read, nor lose the catalog that waits behind it.
struct Unwinding<'a>(&'a Arc<EngineBuilds>);

impl Drop for Unwinding<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let next = self.0.schedule.lock_recover().after_panic();
        if let Some(next) = next
            && let Err(error) = start_thread(self.0, next)
        {
            let newer = self.0.schedule.lock_recover().spawn_failed();
            error_line!("{}", not_started(&error, newer));
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
