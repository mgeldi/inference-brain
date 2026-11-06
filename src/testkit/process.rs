//! Process fixtures for Unix tests: a liveness probe that treats a zombie as dead, a group leader
//! with a worker that outlives it, and a group leader whose worker has left its group. Victims are
//! real `sh` and `sleep` processes.
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// Running or sleeping; a zombie that nobody reaped yet is as good as dead.
pub(crate) fn is_running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit_once(") ")
                .map(|(_, tail)| !tail.starts_with('Z'))
        })
        .unwrap_or(false)
}

/// A model server with a worker of its own group: the leader is a plain `sleep` (after `exec`)
/// and the worker a background `sleep` that outlives it, the way a multi-process backend leaves
/// workers behind when its leader dies. Returns the leader and the PID of the worker; the caller
/// kills both (the worker is not reaped by anyone but `init` once its leader is gone).
pub(crate) fn leader_with_worker() -> (Child, u32) {
    let mut command = Command::new("sh");
    command
        .args(["-c", "sleep 60 & echo $!; exec sleep 60"])
        .stdout(Stdio::piped())
        .process_group(0);
    let mut leader = command.spawn().unwrap();
    let mut line = String::new();
    BufReader::new(leader.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    (leader, line.trim().parse().unwrap())
}

/// A model server whose worker leaves its process group, the way Strata's workers do: the leader
/// is a plain `sleep` (after `exec`) leading a group of its own, and the worker a `sleep` that is
/// its child and leads a group of its own, so a signal to the leader's group never reaches it.
/// `worker_script` runs in the shell before the worker is forked, so the worker inherits what it
/// sets (`trap '' TERM;` makes a worker that ignores SIGTERM); `leader_script` runs before the
/// leader's `exec`, after the worker is forked. Both are in place before the worker's PID is
/// printed, so a signal sent as soon as this returns meets them. Returns the leader and the PID of
/// the worker; the caller ends both.
pub(crate) fn leader_with_escapee(leader_script: &str, worker_script: &str) -> (Child, u32) {
    let mut command = Command::new("bash");
    command
        .args([
            "-c",
            &format!(
                "set -m; {worker_script} (exec sleep 60) & worker=$!; trap - TERM; set +m; \
                 {leader_script} echo $worker; exec sleep 60"
            ),
        ])
        .stdout(Stdio::piped())
        .process_group(0);
    let mut leader = command.spawn().unwrap();
    let mut line = String::new();
    BufReader::new(leader.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    (leader, line.trim().parse().unwrap())
}
