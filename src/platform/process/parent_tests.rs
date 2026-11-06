//! Linux tests of `parent`: the one hop up the process table that the GPU board's lease
//! attribution walks. Only processes the test started itself are read.
use super::*;
use std::process::Stdio;

#[test]
fn the_parent_of_this_process_is_what_the_system_says() {
    let expected = std::os::unix::process::parent_id();

    assert_eq!(
        parent(Pid::from(std::process::id())),
        Some(Pid::from(expected))
    );
}

#[test]
fn the_parent_of_a_child_this_test_started_is_this_process() {
    let mut child = Command::new("sleep")
        .arg("60")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();

    let found = parent(Pid::from(child.id()));

    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(found, Some(Pid::from(std::process::id())));
}

#[test]
fn a_process_that_is_gone_has_no_parent() {
    let mut child = Command::new("true").spawn().unwrap();
    let pid = Pid::from(child.id());
    child.wait().unwrap();

    assert_eq!(parent(pid), None);
}
