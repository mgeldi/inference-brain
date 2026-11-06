//! The descendants of an owned process group that left it.
//!
//! A backend that starts workers of its own may put them into process groups of their own, so a
//! signal to the backend's group never reaches them, and once the leader is gone nothing links
//! them to it any more: the kernel hands them to `init`. A teardown that has to reach every
//! process the backend started therefore looks at the family while the leader is alive
//! ([`Escaped::note`]), remembers each descendant with the birth time it was seen with, and sends
//! its signals to those identities as well ([`Escaped::signal`]), also after the leader has
//! exited. A signal only goes to a process that is provably still the one recorded: the same
//! identity rule as [`super::signal_group_if_same`].
//!
//! The walk is made through `/proc`, so only Linux has it. Windows needs none (every process of
//! the family is in the Job that is terminated), and another Unix system keeps the process-group
//! signal it always had.
use super::{Pid, Signal};

/// The descendants of one process group leader that sit in other process groups, as they were
/// when [`Self::note`] last looked.
#[derive(Debug, Default)]
pub(crate) struct Escaped {
    #[cfg(target_os = "linux")]
    seen: Vec<super::ProcessIdentity>,
}

/// The most descendants one `Escaped` remembers, however often it looks: a backend has a handful
/// of workers, and the reaper looks again every second.
#[cfg(target_os = "linux")]
const MAX_REMEMBERED: usize = 1024;

#[cfg(target_os = "linux")]
impl Escaped {
    /// Remember the descendants of `leader` that are not in its process group, besides those
    /// remembered already. Call it while the leader is alive: from the moment it has exited its
    /// children belong to somebody else.
    pub(crate) fn note(&mut self, leader: Pid) {
        for identity in super::linux::descendants(leader) {
            if self.seen.len() >= MAX_REMEMBERED {
                return;
            }
            let escaped = super::family(identity.pid) != Some(leader);
            if escaped && !self.seen.contains(&identity) {
                self.seen.push(identity);
            }
        }
    }

    /// Send `signal` to every remembered descendant that still is the process it was.
    pub(crate) fn signal(&self, signal: Signal) {
        for identity in &self.seen {
            super::linux::signal_identity(*identity, super::unix::signal_number(signal));
        }
    }

    /// Whether a remembered descendant still runs.
    pub(crate) fn any_running(&self) -> bool {
        self.seen
            .iter()
            .any(|identity| super::linux::runs_as(*identity))
    }
}

/// Without `/proc` there is nothing to remember: a Windows job holds the whole family, and another
/// Unix system keeps the process-group signal it always had.
#[cfg(not(target_os = "linux"))]
impl Escaped {
    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "the signature of the Linux method, which records what it finds"
    )]
    pub(crate) fn note(&mut self, _leader: Pid) {}

    pub(crate) fn signal(&self, _signal: Signal) {}

    pub(crate) fn any_running(&self) -> bool {
        false
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::ProcessIdentity;
    use super::super::{birth, family, in_family};
    use super::*;
    use crate::testkit::{PATIENCE, is_running, leader_with_escapee, wait_until};
    use std::process::{Child, Command};

    /// Ends the leader and the worker of a fixture, whatever the test did to them.
    struct Cleanup(Child, u32);

    impl Drop for Cleanup {
        fn drop(&mut self) {
            if let Some(worker) = libc::pid_t::try_from(self.1).ok().filter(|pid| *pid > 1) {
                // SAFETY: `kill` takes no pointers; `worker` is above 1, so off 0, off init and
                // off every negative id, and it names the `sleep` this fixture started.
                unsafe {
                    libc::kill(worker, libc::SIGKILL);
                }
            }
            crate::platform::process::kill_and_reap(&mut self.0);
        }
    }

    fn fixture(leader_script: &str, worker_script: &str) -> (Cleanup, Pid, Pid) {
        let (leader, worker) = leader_with_escapee(leader_script, worker_script);
        let (leader_pid, worker_pid) = (Pid::from(leader.id()), Pid::from(worker));
        assert_ne!(
            family(worker_pid),
            Some(leader_pid),
            "the fixture's worker is in a group of its own"
        );
        (Cleanup(leader, worker), leader_pid, worker_pid)
    }

    #[test]
    fn a_worker_in_a_group_of_its_own_belongs_to_the_family_of_its_parent() {
        let (_fixture, leader, worker) = fixture("", "");

        assert!(in_family(leader, leader), "the leader is its own family");
        assert!(
            in_family(worker, leader),
            "the process group alone does not see the worker, its parent does"
        );
    }

    #[test]
    fn a_stranger_belongs_to_no_family_of_ours() {
        let (_fixture, leader, _worker) = fixture("", "");

        assert!(!in_family(Pid::from(std::process::id()), leader));
        assert!(!in_family(Pid::from(1), leader), "init is no one's child");
        assert!(!in_family(Pid::from(0), leader), "no process has id 0");
    }

    #[test]
    fn a_worker_that_lost_its_parent_belongs_to_no_family() {
        let (fixture, leader, worker) = fixture("", "");
        let mut fixture = fixture;
        crate::platform::process::kill_and_reap(&mut fixture.0);

        wait_until("the worker to be adopted by someone else", PATIENCE, || {
            !in_family(worker, leader)
        });
    }

    #[test]
    fn a_remembered_worker_is_signalled_while_its_leader_lives() {
        let (_fixture, leader, worker) = fixture("", "");
        let mut escaped = Escaped::default();

        escaped.note(leader);
        assert!(escaped.any_running());
        escaped.signal(Signal::Terminate);

        wait_until("the worker to end", PATIENCE, || !is_running(worker.get()));
        assert!(!escaped.any_running());
    }

    #[test]
    fn a_remembered_worker_is_signalled_after_its_leader_is_gone() {
        let (fixture, leader, worker) = fixture("", "");
        let mut fixture = fixture;
        let mut escaped = Escaped::default();
        escaped.note(leader);
        crate::platform::process::kill_and_reap(&mut fixture.0);
        assert!(
            is_running(worker.get()),
            "the group's kill does not reach the worker"
        );

        escaped.signal(Signal::Kill);

        wait_until("the worker to end", PATIENCE, || !is_running(worker.get()));
    }

    #[test]
    fn the_worker_in_the_group_of_the_leader_is_not_an_escapee() {
        let (leader, worker) = crate::testkit::leader_with_worker();
        let _fixture = Cleanup(leader, worker);
        let leader = Pid::from(_fixture.0.id());
        let mut escaped = Escaped::default();

        escaped.note(leader);

        assert!(
            !escaped.any_running(),
            "a worker of the group is the group signal's"
        );
    }

    #[test]
    fn a_process_that_took_the_pid_of_a_remembered_one_is_not_signalled() {
        let (_fixture, leader, worker) = fixture("", "");
        let mut escaped = Escaped::default();
        escaped.note(leader);
        // The same pid with another birth time: what a recycled pid looks like.
        let wrong = ProcessIdentity {
            pid: worker,
            birth: birth(worker).map(|born| born + 1),
        };
        escaped.seen = vec![wrong];

        escaped.signal(Signal::Kill);

        // negative assertion: bounded observation window
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(is_running(worker.get()), "another process's birth time");
        assert!(!escaped.any_running(), "and it does not run as that one");
    }

    #[test]
    fn nothing_is_remembered_of_a_process_with_no_children() {
        let mut quiet = Command::new("sleep").arg("60").spawn().unwrap();
        let mut escaped = Escaped::default();

        escaped.note(Pid::from(quiet.id()));

        assert!(!escaped.any_running());
        crate::platform::process::kill_and_reap(&mut quiet);
    }
}
