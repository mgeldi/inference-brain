//! Linux tests of `oom_score_adj`: a process of this user can be made a likelier victim of the
//! kernel's out-of-memory killer without any privilege, it is never made a less likely one, and
//! only a child the test spawned is touched.
use super::*;
use crate::testkit::{PATIENCE, wait_until};

fn spawn_sleeper() -> OwnedProcess {
    let mut sleeper = Command::new("sleep");
    sleeper.arg("30");
    spawn_owned(&mut sleeper).unwrap()
}

/// A child that has raised its own value to `own` (which needs no privilege) before it sleeps:
/// what a backend inherits from a daemon started with a value of its own.
fn spawn_sleeper_with(own: i32) -> OwnedProcess {
    let mut sleeper = Command::new("sh");
    sleeper.args([
        "-c",
        &format!("echo {own} > /proc/self/oom_score_adj; exec sleep 30"),
    ]);
    let child = spawn_owned(&mut sleeper).unwrap();
    wait_until("the child raised its own value", PATIENCE, || {
        oom_score_adj(child.id()).is_ok_and(|value| value == own)
    });
    child
}

#[test]
fn a_child_can_be_made_a_likely_oom_victim() {
    let mut child = spawn_sleeper();

    set_oom_score_adj(child.id(), 500).unwrap();

    assert_eq!(oom_score_adj(child.id()).unwrap(), 500);
    child.kill_and_reap();
}

#[test]
fn a_value_is_never_lowered_and_that_is_not_an_error() {
    let mut child = spawn_sleeper_with(700);

    // Lowering needs a privilege the daemon does not have; it is not asked for.
    set_oom_score_adj(child.id(), 500).unwrap();
    assert_eq!(oom_score_adj(child.id()).unwrap(), 700);
    set_oom_score_adj(child.id(), 700).unwrap();
    assert_eq!(oom_score_adj(child.id()).unwrap(), 700);
    child.kill_and_reap();
}
