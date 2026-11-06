//! `write_fake_server` must hand back a script that can be run at once, however many other test
//! threads are forking at that moment.
//!
//! A child forked while this process holds a descriptor open for writing keeps its copy until it
//! execs. The kernel counts that copy as a writer, so running the script in that window fails
//! with "Text file busy" even after this process has closed its own descriptor. Renaming the file
//! does not help: it is the same file.

use super::TempDir;
use super::backend::write_fake_server;
use std::collections::VecDeque;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long each forked child sits between its fork and its exec.
const FORK_TO_EXEC: Duration = Duration::from_millis(15);

/// Forks children that linger before their exec, back to back, until `stop` is set. Whatever
/// descriptors are open in this process at one of those forks stay open in that child for
/// `FORK_TO_EXEC`.
fn keep_forking(stop: &AtomicBool) {
    let mut children: VecDeque<Child> = VecDeque::new();
    while !stop.load(Ordering::SeqCst) {
        let mut command = Command::new("true");
        // SAFETY: the closure only sleeps, and sleeping is safe between fork and exec.
        unsafe {
            command.pre_exec(|| {
                std::thread::sleep(FORK_TO_EXEC);
                Ok(())
            });
        }
        if let Ok(child) = command.spawn() {
            children.push_back(child);
        }
        if children.len() > 16
            && let Some(mut oldest) = children.pop_front()
        {
            // best effort: the child only has to be reaped
            let _ = oldest.wait();
        }
    }
    for mut child in children {
        // best effort: as above
        let _ = child.wait();
    }
}

#[test]
fn a_fake_server_can_be_run_at_once_while_other_threads_are_forking() {
    let temp = TempDir::new("fake-server-fork");
    let stop = Arc::new(AtomicBool::new(false));
    let forkers: Vec<_> = (0..4)
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || keep_forking(&stop))
        })
        .collect();
    // The script is never read past `exit 0`; the padding only keeps a writer open for long
    // enough that a fork is likely to land inside that time.
    let script = format!("#!/bin/sh\nexit 0\n{}\n", "#".repeat(8 * 1024 * 1024));

    let mut failures = Vec::new();
    for round in 0..25 {
        let path = temp.join(format!("server-{round}"));
        write_fake_server(&path, &script);
        match Command::new(&path).status() {
            Ok(status) if status.success() => {}
            Ok(status) => failures.push(format!("round {round}: {status}")),
            Err(error) => failures.push(format!("round {round}: {error}")),
        }
        std::fs::remove_file(&path).unwrap();
    }

    stop.store(true, Ordering::SeqCst);
    for forker in forkers {
        forker.join().unwrap();
    }
    assert!(failures.is_empty(), "{failures:?}");
}
