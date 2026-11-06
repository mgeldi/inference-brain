//! What only Linux can do for a process family: adopt orphaned descendants (a child subreaper),
//! collect them, and walk the descendants of a process through `/proc` to signal each one while
//! its identity is pinned (a pidfd where the kernel has them). Also what `/proc` says about
//! other processes for the host-performance hold: which ones run and how they were started. And
//! how willing the kernel's out-of-memory killer is to pick a process (`oom_score_adj`).
use super::forward::Delivered;
use super::unix::{birth_from_stat, kill_target};
use super::{Pid, ProcessIdentity, Scope};
use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

/// This process as the reaper of its descendants: a descendant whose parent exits is adopted by
/// it and not by `init`, so none of them escapes a protected command unseen. The earlier setting
/// is restored when the guard is dropped.
pub(crate) struct Subreaper(libc::c_int);

impl Subreaper {
    pub(crate) fn install() -> io::Result<Self> {
        let mut previous: libc::c_int = 0;
        // SAFETY: `PR_GET_CHILD_SUBREAPER` stores one `int` through the pointer, which refers to
        // a live, exclusively borrowed `c_int`.
        let read = unsafe { libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut previous) };
        if read != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `PR_SET_CHILD_SUBREAPER` takes a flag and no pointer.
        if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(previous))
    }
}

impl Drop for Subreaper {
    fn drop(&mut self) {
        // SAFETY: `PR_SET_CHILD_SUBREAPER` takes a flag and no pointer. The result is not used: a
        // setting that cannot be restored leaves this short-lived command process a subreaper.
        unsafe {
            libc::prctl(libc::PR_SET_CHILD_SUBREAPER, self.0);
        }
    }
}

/// What one look at the children of a [`Subreaper`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reaped {
    /// One child had exited and was collected; there may be more.
    One,
    /// Children are left and none has exited yet.
    NoneYet,
    /// No child is left to wait for.
    NoChildren,
}

/// Collect one exited child, whichever it is, without blocking. Only for a process that owns all
/// of its children, such as a subreaper: this takes any child, not a chosen one. An interrupted
/// call is an [`io::ErrorKind::Interrupted`] error; the caller looks again.
pub(crate) fn reap_any_child() -> io::Result<Reaped> {
    let mut status = 0;
    // SAFETY: `status` is a live, exclusively borrowed `c_int`; `WNOHANG` keeps the call from
    // blocking. `-1` waits for any child, which is the point of this function (see above).
    let reaped = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
    if reaped > 0 {
        return Ok(Reaped::One);
    }
    if reaped == 0 {
        return Ok(Reaped::NoneYet);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ECHILD) {
        Ok(Reaped::NoChildren)
    } else {
        Err(error)
    }
}

/// One walk over the descendants of a process, delivering one signal to each of them once.
pub(super) struct Walk<'a> {
    pub(super) signal: libc::c_int,
    pub(super) delivered: &'a mut Delivered,
    /// A group that already received the signal from the kernel: its members are skipped.
    pub(super) spared_group: Option<libc::pid_t>,
}

impl Walk<'_> {
    /// Signal every descendant of `parent`, children after their own descendants. `birth` is the
    /// birth time `parent` was seen with: a PID recycled since is not walked.
    pub(super) fn descendants_of(&mut self, parent: Pid, birth: Option<u64>) {
        let Ok(directory) = File::open(format!("/proc/{parent}")) else {
            return;
        };
        // This proc directory refers to the captured process even if the numeric PID is
        // recycled while we traverse its threads.
        let anchored = format!("/proc/self/fd/{}", directory.as_raw_fd());
        if birth_at(&format!("{anchored}/stat")) != birth {
            return;
        }
        let Ok(tasks) = std::fs::read_dir(format!("{anchored}/task")) else {
            return;
        };
        let mut seen = HashSet::new();
        for task in tasks.flatten() {
            self.signal_new_children(&task.path().join("children"), &mut seen, parent, birth);
        }
    }

    /// Signal the children one task lists in its `children` file, except those `seen` already:
    /// a child listed by more than one task is signalled once.
    fn signal_new_children(
        &mut self,
        children_file: &std::path::Path,
        seen: &mut HashSet<Pid>,
        parent: Pid,
        birth: Option<u64>,
    ) {
        for child in children_of(children_file) {
            if seen.insert(child) {
                self.signal_child(child, parent, birth);
            }
        }
    }

    /// Signal `child`, a child of `parent` according to `parent`'s task list, if it still is
    /// that process.
    fn signal_child(&mut self, child: Pid, parent: Pid, birth: Option<u64>) {
        // The same guard as every `kill`: a listed child is never 0 or 1, but it is not taken
        // on the kernel's word.
        let Some(raw_child) = kill_target(child, Scope::Process) else {
            return;
        };
        let Ok(directory) = File::open(format!("/proc/{child}")) else {
            return;
        };
        let Ok(stat) =
            std::fs::read_to_string(format!("/proc/self/fd/{}/stat", directory.as_raw_fd()))
        else {
            return;
        };
        let Some(original) = birth_from_stat(&stat) else {
            return;
        };
        // Reject a PID recycled since the parent's children snapshot.
        if parent_of(&stat) != Some(parent) || super::birth(parent) != birth {
            return;
        }
        let pinned = pidfd_open(raw_child);
        if super::birth(child) != Some(original) {
            return;
        }
        self.descendants_of(child, Some(original));
        if !self.delivered.insert((child, Some(original))) {
            return;
        }
        let spared = self.spared_group.is_some_and(|group| {
            // SAFETY: `getpgid` takes no pointers and sends nothing; a process that is gone gives
            // -1, which is never the spared group.
            let leader = unsafe { libc::getpgid(raw_child) };
            leader == group
        });
        if spared {
            return;
        }
        if let Some(pinned) = pinned {
            pidfd_send_signal(&pinned, self.signal);
        } else if super::birth(child) == Some(original) {
            // Compatibility fallback for kernels without pidfds.
            // SAFETY: `kill` takes no pointers; `kill_target` kept `raw_child` above 1, so off 0,
            // off 1 and off every negative id, and the birth time was checked in the condition above.
            unsafe {
                libc::kill(raw_child, self.signal);
            }
        }
    }
}

/// How far up the parents `descends_from` looks: a chain of processes this deep is no backend.
const MAX_ANCESTORS: usize = 256;

/// The most descendants `descendants` lists: a backend's workers are a handful, and a runaway
/// fork must not make a teardown walk the whole table.
const MAX_DESCENDANTS: usize = 4096;

/// Whether `ancestor` is one of the parents of `pid`, found by following the parent each
/// `/proc/<pid>/stat` names. A process whose parent died is the child of `init` or of a
/// subreaper from then on, and no longer descends from what it was started under.
pub(super) fn descends_from(pid: Pid, ancestor: Pid) -> bool {
    let mut current = pid;
    for _ in 0..MAX_ANCESTORS {
        let Some(parent) = parent(current) else {
            return false;
        };
        if parent == ancestor {
            return true;
        }
        if parent.get() <= 1 {
            return false;
        }
        current = parent;
    }
    false
}

/// The parent `/proc/<pid>/stat` names for `pid`; `None` when the process is gone or its `stat`
/// cannot be read.
pub(super) fn parent(pid: Pid) -> Option<Pid> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parent_of(&stat)
}

/// Every process that descends from `root` now, each with the birth time it was seen with, the
/// children of a process before theirs. A child listed by the kernel that does not name the
/// process it was listed under as its parent (a PID recycled since) is left out, and so are the
/// children listed under a parent that was not the process it was when the walk reached it by the
/// time they were listed.
pub(super) fn descendants(root: Pid) -> Vec<ProcessIdentity> {
    let mut found = Vec::new();
    let Some(root_birth) = super::birth(root) else {
        return found;
    };
    let mut seen = HashSet::from([root]);
    let mut parents = vec![(root, root_birth)];
    while let Some((parent, parent_birth)) = parents.pop() {
        let children = children_listed_under(parent);
        if super::birth(parent) != Some(parent_birth) {
            continue;
        }
        for child in children {
            if found.len() >= MAX_DESCENDANTS {
                return found;
            }
            if !seen.insert(child) {
                continue;
            }
            if let Some(birth) = birth_under(child, parent) {
                found.push(ProcessIdentity {
                    pid: child,
                    birth: Some(birth),
                });
                parents.push((child, birth));
            }
        }
    }
    found
}

/// The children every task of `parent` lists.
fn children_listed_under(parent: Pid) -> Vec<Pid> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{parent}/task")) else {
        return Vec::new();
    };
    tasks
        .flatten()
        .flat_map(|task| children_of(&task.path().join("children")))
        .collect()
}

/// The birth time of `child`, when it is a child of `parent` now.
fn birth_under(child: Pid, parent: Pid) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{child}/stat")).ok()?;
    (parent_of(&stat) == Some(parent))
        .then(|| birth_from_stat(&stat))
        .flatten()
}

/// Whether `identity` is still a process that runs: born when it was recorded, and not a zombie
/// that only waits to be collected.
pub(super) fn runs_as(identity: ProcessIdentity) -> bool {
    let Some(stat) = std::fs::read_to_string(format!("/proc/{}/stat", identity.pid)).ok() else {
        return false;
    };
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, fields)| fields.split_whitespace().next());
    birth_from_stat(&stat) == identity.birth && !matches!(state, Some("Z" | "X"))
}

/// Send `signal` to the process `identity` names, if it is still that process. The pidfd opened
/// for the signal is checked against the birth time after it is opened, so the signal can only
/// reach the process that was recorded, never one that took its PID since.
pub(super) fn signal_identity(identity: ProcessIdentity, signal: libc::c_int) {
    let (Some(raw), Some(birth)) = (kill_target(identity.pid, Scope::Process), identity.birth)
    else {
        return;
    };
    let pinned = pidfd_open(raw);
    if super::birth(identity.pid) != Some(birth) {
        return;
    }
    if let Some(pinned) = pinned {
        pidfd_send_signal(&pinned, signal);
    } else {
        // Compatibility fallback for kernels without pidfds.
        // SAFETY: `kill` takes no pointers; `kill_target` kept `raw` above 1, so off 0, off 1 and
        // off every negative id, and the birth time was checked just above.
        unsafe {
            libc::kill(raw, signal);
        }
    }
}

/// The birth time in the `stat` file at `path`.
fn birth_at(path: &str) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|stat| birth_from_stat(&stat))
}

/// The children one task of a process lists in its `children` file.
fn children_of(file: &std::path::Path) -> Vec<Pid> {
    std::fs::read_to_string(file)
        .map(|children| {
            children
                .split_whitespace()
                .filter_map(|pid| pid.parse::<u32>().ok())
                .map(Pid::from)
                .collect()
        })
        .unwrap_or_default()
}

/// The parent PID in the text of a `/proc/<pid>/stat` line.
fn parent_of(stat: &str) -> Option<Pid> {
    stat.rsplit_once(')')
        .and_then(|(_, fields)| fields.split_whitespace().nth(1))
        .and_then(|pid| pid.parse::<u32>().ok())
        .map(Pid::from)
}

/// A handle that names the process `raw` is now, whatever the number is later; `None` where the
/// kernel has no pidfds or the process is gone.
fn pidfd_open(raw: libc::pid_t) -> Option<OwnedFd> {
    // SAFETY: `pidfd_open` takes a PID and flags and no pointer; `raw` came from `kill_target`,
    // so it is above 1, and opening a pidfd sends nothing.
    let descriptor = unsafe { libc::syscall(libc::SYS_pidfd_open, raw, 0) };
    let descriptor = libc::c_int::try_from(descriptor)
        .ok()
        .filter(|descriptor| *descriptor >= 0)?;
    // SAFETY: the kernel just made this descriptor (checked `>= 0` above) and nothing else owns
    // it; the `OwnedFd` closes it.
    Some(unsafe { OwnedFd::from_raw_fd(descriptor) })
}

fn pidfd_send_signal(pinned: &OwnedFd, signal: libc::c_int) {
    // SAFETY: `pinned` keeps the pidfd open for the whole call, so the signal can only reach the
    // process it was opened for, never a recycled PID; the info pointer is null (the kernel
    // fills it in) and the flags are 0. The result is not used: the process may have exited since
    // it was pinned.
    unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            pinned.as_raw_fd(),
            signal,
            std::ptr::null::<libc::siginfo_t>(),
            0,
        );
    }
}

/// Every process id `/proc` lists right now.
#[cfg(feature = "host-performance")]
pub(crate) fn running_pids() -> io::Result<Vec<Pid>> {
    Ok(std::fs::read_dir("/proc")?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .map(Pid::from)
        .collect())
}

/// The arguments `pid` was started with, the program first; `None` when the process is gone or
/// its command line cannot be read.
#[cfg(feature = "host-performance")]
pub(crate) fn command_line(pid: Pid) -> Option<Vec<std::ffi::OsString>> {
    use std::os::unix::ffi::OsStringExt;
    let bytes = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    Some(
        bytes
            .split(|byte| *byte == 0)
            .map(|argument| std::ffi::OsString::from_vec(argument.to_vec()))
            .collect(),
    )
}

/// Makes the kernel's out-of-memory killer more willing to pick `pid`: `adj` in -1000..=1000 is
/// added to the badness of the process, so a positive value makes it a likelier victim. It only
/// ever raises: a process that already has `adj` or more (a child that inherited it from a daemon
/// that was started with one) is left as it is and that is success, since lowering needs a
/// privilege and would only fail. Raising needs none for a process of the same user. The only
/// place that names the file in `/proc`.
///
/// A write that is refused with `PermissionDenied` is tried again for [`EXEC_PATIENCE`]: while a
/// process is inside `execve` its new address space is not dumpable, so the kernel lists its
/// `/proc/<pid>` files as owned by root until the exec has finished (some 10 µs, longer when the
/// child is preempted). A spawn only waits for the first exec, and a launcher script
/// (`#!/usr/bin/env ...`) execs again right after, so a write that follows the spawn closely can
/// land in that window. The refusal then says nothing about the process, and a backend that kept
/// its old value would be spared by the out-of-memory killer. A process that is gone
/// (`NotFound`) or any other refusal is final at once.
pub(crate) fn set_oom_score_adj(pid: Pid, adj: i32) -> io::Result<()> {
    set_oom_score_adj_observed(pid, adj, EXEC_PATIENCE, |_| {})
}

/// [`set_oom_score_adj`] with the time a refusal is tried again for named, and `refused` told of
/// every refusal before the next attempt: a test holds a process in a refusal and lifts it when
/// the refusal has been seen.
pub(super) fn set_oom_score_adj_observed(
    pid: Pid,
    adj: i32,
    patience: Duration,
    mut refused: impl FnMut(&io::Error),
) -> io::Result<()> {
    if oom_score_adj(pid).is_ok_and(|current| current >= adj) {
        return Ok(());
    }
    retry_while_denied(patience, EXEC_POLL, || {
        let result = std::fs::write(format!("/proc/{pid}/oom_score_adj"), adj.to_string());
        if let Err(error) = &result {
            refused(error);
        }
        result
    })
}

/// How long a refused write to `/proc/<pid>/oom_score_adj` is tried again: far longer than an exec
/// takes, so that only a refusal that is not about an exec in progress (a hardened `/proc`) ends
/// the attempt by spending it.
const EXEC_PATIENCE: Duration = Duration::from_millis(200);
/// The pause between two such attempts: longer than the window of an exec, short enough to cost
/// nothing when the first attempt succeeds.
const EXEC_POLL: Duration = Duration::from_millis(1);

/// `attempt` until it is not refused with `PermissionDenied`, or until `patience` is spent (then
/// the last refusal is the answer). Any other result, success included, is final.
pub(super) fn retry_while_denied(
    patience: Duration,
    poll: Duration,
    mut attempt: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let deadline = Instant::now() + patience;
    loop {
        match attempt() {
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied && Instant::now() < deadline =>
            {
                std::thread::sleep(poll);
            }
            result => return result,
        }
    }
}

/// The `oom_score_adj` of `pid` as the kernel holds it.
pub(crate) fn oom_score_adj(pid: Pid) -> io::Result<i32> {
    std::fs::read_to_string(format!("/proc/{pid}/oom_score_adj"))?
        .trim()
        .parse()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
