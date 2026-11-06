//! `stop_backends`: the last line of a test that launches a fake backend. Without it the child
//! can still write into the test's directory while the directory is being removed.
use super::stop_backends;
use crate::supervisor::Supervisor;
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};

#[test]
fn stop_backends_leaves_no_child_alive_to_write_into_the_test_directory() {
    let temp = TempDir::new("daemon");
    let mut supervisor = Supervisor::new(
        config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
        None,
    );
    // Right after the launch returns: the child is spawned and may not have run its first line.
    supervisor.start_fallback().unwrap();
    let pid = supervisor.current_pids().0.unwrap();
    assert!(crate::platform::process::alive(pid));

    stop_backends(&mut supervisor);

    assert!(!crate::platform::process::alive(pid));
    assert_eq!(supervisor.current_pids(), (None, None));
}
