//! A backend child together with the descendants that left its process group.
//!
//! Strata's workers put themselves into process groups of their own, so a signal to the group
//! the daemon made for the backend never reaches them. `Family` is what a teardown signals: the
//! child's group as ever, and, for a child torn down as a group ([`Scope::Group`]), every
//! descendant that is not in that group, remembered with its birth time while the leader was
//! alive so that it is reached after the leader is gone too (`platform::process::Escaped`). Where
//! the platform lists no descendants this is the child and its group, as before. A stop that asks
//! the backend to shut itself down first notes the workers before it asks ([`Workers`]): the
//! leader may be gone before the teardown begins.
use super::Reapable;
use crate::platform::process::{Escaped, Scope, Signal};
use crate::units::Pid;
use std::io;
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

/// How often [`Family::sweep`] looks for descendants that are still running.
const SWEEP_POLL: Duration = Duration::from_millis(25);

/// How long [`Family::sweep`] looks for the descendants it sent SIGKILL to to be gone. A killed
/// process ends in milliseconds; one that is tearing down a GPU context can take longer, and a
/// stop that returns then leaves it to finish (the wait for the device memory that follows every
/// stop covers what it still holds).
const SWEEP_SETTLE: Duration = Duration::from_secs(1);

/// A backend child and what it started outside its process group.
pub(super) struct Family {
    child: Child,
    escaped: Escaped,
}

impl Family {
    pub(super) fn new(child: Child) -> Self {
        Self {
            child,
            escaped: Escaped::default(),
        }
    }
}

/// Waits until no remembered descendant runs, or `deadline`.
fn wait_until(escaped: &Escaped, deadline: Instant) {
    while escaped.any_running() && Instant::now() < deadline {
        std::thread::sleep(SWEEP_POLL);
    }
}

/// The descendants in `escaped` get until `deadline` to be gone, then the ones that are left are
/// killed and looked for ([`SWEEP_SETTLE`]). Quick when none runs.
fn end(escaped: &Escaped, deadline: Instant) {
    wait_until(escaped, deadline);
    escaped.signal(Signal::Kill);
    wait_until(escaped, Instant::now() + SWEEP_SETTLE);
}

/// The workers a model started outside its process group, noted while the model runs. A backend
/// that is asked to shut itself down ends its leader before any teardown begins, and its workers
/// are nobody's from then on: they are noted first, and ended when the stop is over.
pub(crate) struct Workers {
    escaped: Escaped,
}

impl Workers {
    /// The workers of the model `leader` now, none for a model that is not torn down as a group
    /// (`scope`).
    pub(crate) fn note(leader: Pid, scope: Scope) -> Self {
        let mut escaped = Escaped::default();
        if scope == Scope::Group {
            escaped.note(leader);
        }
        Self { escaped }
    }

    /// The model has stopped: SIGTERM to the workers that still run (a native shutdown ends the
    /// leader without a signal, so they have had none; one that has had it is told again, which
    /// changes nothing), until `deadline` to follow, then SIGKILL for the ones that are left and
    /// up to [`SWEEP_SETTLE`] to see them go. Nothing is waited for when none runs.
    pub(crate) fn end(&self, deadline: Instant) {
        self.escaped.signal(Signal::Terminate);
        end(&self.escaped, deadline);
    }
}

impl Reapable for Family {
    fn pid(&self) -> Pid {
        Reapable::pid(&self.child)
    }

    /// The group's signal, and the same signal to each descendant outside it. The family is
    /// looked at first: once the signal has made the leader exit its children are not its own
    /// any more. The group's own result is the answer.
    fn signal(&mut self, scope: Scope, signal: Signal) -> io::Result<()> {
        if scope == Scope::Group {
            self.escaped.note(self.pid());
        }
        let result = Reapable::signal(&mut self.child, scope, signal);
        if scope == Scope::Group {
            self.escaped.signal(signal);
        }
        result
    }

    fn reap(&mut self, scope: Scope) -> io::Result<Option<ExitStatus>> {
        Reapable::reap(&mut self.child, scope)
    }

    /// The leader is gone: give the descendants that left its group until `deadline` to follow,
    /// then end the ones that are left and look for their end for a moment ([`SWEEP_SETTLE`]).
    /// Nothing started by the backend outlives its stop.
    fn sweep(&mut self, scope: Scope, deadline: Instant) {
        if scope != Scope::Group {
            return;
        }
        end(&self.escaped, deadline);
    }
}
