//! How a tool of an install is ended when the job is cancelled or the tool outlives its deadline.
//!
//! A plain tool leads a process group of its own, and the group is SIGKILLed ([`Ending::Group`]).
//! A build is different: `cmake` runs `ninja`, and `ninja` puts every compile job (`nvcc`, `cc1plus`
//! and their helpers) into a process group of its own, so a signal to the group of `cmake` reaches
//! none of them, and SIGKILL leaves `ninja` no chance to pass a stop on. [`Ending::Family`] notes the
//! descendants that sit outside the group while the leader is alive (`platform::process::Escaped`),
//! sends SIGTERM to the group and to each of them, gives them `grace` to go, and only then SIGKILLs
//! the group and every one that is left. No compiler of a cancelled build keeps writing into the
//! stage that the caller is about to remove.
//!
//! Start at [`Ending::end`]. Every signal goes through `platform::process`; the leader is collected
//! last, so its group id is ours until the group has had the SIGKILL. Linux notes the descendants,
//! Windows ends the whole Job, and another Unix system ends the group as before.
use crate::platform::process::{Escaped, OwnedProcess, Signal};
use std::time::{Duration, Instant};

/// How often the descendants that were sent SIGTERM are looked at.
const POLL: Duration = Duration::from_millis(25);

/// How long the descendants that were sent SIGKILL are looked for. A killed process ends in
/// milliseconds; a compiler that is giving back a large amount of memory can take a moment.
const SETTLE: Duration = Duration::from_secs(2);

/// The time a build's processes are given to end after SIGTERM: `ninja` stops its jobs and a
/// compiler removes its partial output in well under a second, and the rest is slack for a PC whose
/// processor cores are all busy with the compile jobs.
pub(super) const BUILD_GRACE: Duration = Duration::from_secs(8);

/// What is ended when a tool is stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Ending {
    /// The tool's process group, which holds everything an ordinary tool starts.
    #[default]
    Group,
    /// The tool's process group and the descendants outside it, with `grace` after SIGTERM.
    Family { grace: Duration },
}

impl Ending {
    /// Ends `child` as this kind says and collects its exit.
    pub(super) fn end(self, child: &mut OwnedProcess) {
        match self {
            Self::Group => child.kill_and_reap(),
            Self::Family { grace } => end_family(child, grace),
        }
    }
}

fn end_family(child: &mut OwnedProcess, grace: Duration) {
    let mut escaped = Escaped::default();
    escaped.note(child.id());
    // best effort: a group that cannot be signalled is ended by the SIGKILL below
    let _ = child.signal(Signal::Terminate);
    // Looked at again: what a job started while the signal was on its way is ended too.
    escaped.note(child.id());
    escaped.signal(Signal::Terminate);
    wait_while_running(&escaped, grace);
    // The leader is collected only now, so its group is still ours for this signal.
    child.kill_and_reap();
    escaped.signal(Signal::Kill);
    wait_while_running(&escaped, SETTLE);
}

/// Waits until no noted descendant runs, or `bound` has passed. Quick when none runs.
fn wait_while_running(escaped: &Escaped, bound: Duration) {
    let deadline = Instant::now() + bound;
    while escaped.any_running() && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::platform::process::{Scope, signal_pid};
    use crate::testkit::{PATIENCE, is_running, leader_with_escapee, wait_until};
    use crate::units::Pid;

    /// Ends the leader and the worker of a fixture, whatever the test did to them.
    struct Fixture {
        leader: Option<OwnedProcess>,
        worker: u32,
    }

    impl Fixture {
        fn new(leader_script: &str, worker_script: &str) -> Self {
            let (leader, worker) = leader_with_escapee(leader_script, worker_script);
            Self {
                leader: Some(OwnedProcess::adopt(leader)),
                worker,
            }
        }

        fn leader(&mut self) -> &mut OwnedProcess {
            self.leader.as_mut().unwrap()
        }

        fn leader_pid(&self) -> u32 {
            self.leader.as_ref().unwrap().id().get()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // best effort: a worker that is gone already cannot be signalled again
            let _ = signal_pid(Pid::from(self.worker), Scope::Process, Signal::Kill);
            if let Some(leader) = &mut self.leader {
                leader.kill_and_reap();
            }
        }
    }

    const FAMILY: Ending = Ending::Family {
        grace: Duration::from_millis(300),
    };

    #[test]
    fn a_worker_of_a_group_of_its_own_is_ended_with_the_family() {
        let mut fixture = Fixture::new("", "");
        let (leader, worker) = (fixture.leader_pid(), fixture.worker);
        assert!(is_running(worker), "the fixture's worker runs");

        FAMILY.end(fixture.leader());

        assert!(!is_running(worker), "the worker of its own group is gone");
        assert!(!is_running(leader), "the leader is gone and collected");
    }

    #[test]
    fn a_worker_that_ignores_sigterm_is_killed_when_the_grace_is_over() {
        let mut fixture = Fixture::new("", "trap '' TERM;");
        let worker = fixture.worker;

        FAMILY.end(fixture.leader());

        wait_until(
            "the worker that ignores SIGTERM to be killed",
            PATIENCE,
            || !is_running(worker),
        );
    }

    #[test]
    fn a_leader_that_ignores_sigterm_is_killed_too() {
        let mut fixture = Fixture::new("trap '' TERM;", "");
        let (leader, worker) = (fixture.leader_pid(), fixture.worker);

        FAMILY.end(fixture.leader());

        assert!(!is_running(leader));
        wait_until("the worker to end", PATIENCE, || !is_running(worker));
    }

    #[test]
    fn the_group_ending_leaves_a_worker_of_a_group_of_its_own() {
        let mut fixture = Fixture::new("", "");
        let worker = fixture.worker;

        Ending::Group.end(fixture.leader());

        assert!(is_running(worker), "the group's SIGKILL never reaches it");
    }
}
