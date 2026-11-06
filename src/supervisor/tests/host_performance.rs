use super::*;
use crate::host_performance::ProviderError;

#[derive(Debug)]
struct TestHostProfile {
    events: Arc<Mutex<Vec<&'static str>>>,
    fail: bool,
}
impl crate::host_performance::ProfileProvider for TestHostProfile {
    fn hold(&mut self) -> Result<u32, ProviderError> {
        if self.fail {
            return Err("test PPD failure".into());
        }
        self.events.lock_recover().push("hold");
        Ok(1)
    }
    fn release(&mut self, _: u32) {
        self.events.lock_recover().push("release");
    }
    fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
        let held = self.events.lock_recover().last().copied() == Some("hold");
        Ok(("performance".into(), if held { vec![1] } else { vec![] }))
    }
}
#[test]
fn host_performance_acquires_before_spawn_retains_across_switch_and_releases_after_stop() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let events = Arc::new(Mutex::new(Vec::new()));
    supervisor.performance.set_host_performance_for_test(
        crate::host_performance::HostPerformance::test_provider(Box::new(TestHostProfile {
            events: events.clone(),
            fail: false,
        })),
    );
    supervisor.start_fallback().unwrap();
    assert_eq!(*events.lock_recover(), vec!["hold"]);
    supervisor.start_fallback().unwrap();
    assert_eq!(
        *events.lock_recover(),
        vec!["hold"],
        "replacement must overlap outgoing hold"
    );
    supervisor.stop_child().unwrap();
    wait_until("the outgoing hold to be released", PATIENCE, || {
        events.lock_recover().len() >= 2
    });
    assert!(supervisor.primary.child.is_none());
    assert_eq!(*events.lock_recover(), vec!["hold", "release"]);
}
#[test]
fn host_performance_acquisition_failure_keeps_old_backend_and_never_spawns() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    // The catalog requires the hold; without that a failed hold is a start without one
    // (`performance_hold_tests`).
    config.settings.performance_hold = crate::config::HoldPolicy::Required;
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    let old_pid = supervisor.primary.child.as_ref().unwrap().id();
    supervisor.performance.set_host_performance_for_test(
        crate::host_performance::HostPerformance::test_provider(Box::new(TestHostProfile {
            events: Arc::new(Mutex::new(Vec::new())),
            fail: true,
        })),
    );
    let error = supervisor.start_fallback().unwrap_err();
    assert!(
        error.to_string().contains("performance power profile"),
        "{error}"
    );
    assert_eq!(supervisor.primary.child.as_ref().unwrap().id(), old_pid);
}

#[test]
fn host_performance_approval_and_primary_share_hold_until_both_stop() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.approval_model = Some(FALLBACK_MODEL_KEY.into());
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let events = Arc::new(Mutex::new(Vec::new()));
    supervisor.performance.set_host_performance_for_test(
        crate::host_performance::HostPerformance::test_provider(Box::new(TestHostProfile {
            events: events.clone(),
            fail: false,
        })),
    );
    supervisor.start_fallback().unwrap();
    supervisor
        .start_approval_sidecar(EventKind::Switched)
        .unwrap();
    supervisor.stop_child().unwrap();
    assert!(supervisor.approval.child.is_some());
    assert_eq!(*events.lock_recover(), vec!["hold"]);
    supervisor.stop_approval_child().unwrap();
    wait_until("the shared hold to be released", PATIENCE, || {
        events.lock_recover().len() >= 2
    });
    assert_eq!(*events.lock_recover(), vec!["hold", "release"]);
}

#[test]
fn host_performance_remains_until_pending_cache_write_is_joined() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.prompt_cache = true;
    config.settings.prompt_cache_dir = temp.join("cache");
    let command = build_command(&config, &fallback_request(&config)).unwrap();
    let cache = crate::prompt_cache::prepare(
        config.prompt_cache_settings(),
        &crate::testkit::plan_of(&command),
    );
    let (pending, finish) = crate::prompt_cache::delayed_test_write(cache, b"checkpoint");
    config.settings.prompt_cache = false;
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let events = Arc::new(Mutex::new(Vec::new()));
    supervisor.performance.set_host_performance_for_test(
        crate::host_performance::HostPerformance::test_provider(Box::new(TestHostProfile {
            events: events.clone(),
            fail: false,
        })),
    );
    supervisor.start_fallback().unwrap();
    supervisor.pending_prompt_cache_write = Some(pending);
    supervisor.stop_child().unwrap();
    assert!(supervisor.primary.child.is_none());
    assert_eq!(*events.lock_recover(), vec!["hold"]);
    assert!(
        !supervisor
            .pending_prompt_cache_write
            .as_ref()
            .unwrap()
            .finished()
    );
    finish.send(()).unwrap();
    supervisor.finish_prompt_cache_write(true);
    assert_eq!(*events.lock_recover(), vec!["hold", "release"]);
}

/// The end of a launch takes its lease out of the state **whether or not the stop found a
/// process**, and retires it with the process it bound only when there is one. A lease with no
/// process to retire into is dropped, and `PerformanceLease::drop` is what releases the power
/// hold: a stop that kept the lease because it found no pid would leave the hold up until some
/// later install, reap or struct drop released it.
#[test]
fn host_performance_a_stop_with_no_pid_releases_the_power_hold() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.prompt_cache = true;
    config.settings.prompt_cache_dir = temp.join("cache");
    let command = build_command(&config, &fallback_request(&config)).unwrap();
    let cache = crate::prompt_cache::prepare(
        config.prompt_cache_settings(),
        &crate::testkit::plan_of(&command),
    );
    // The cache launch is for the parked write this stop hands off, and for nothing else: the
    // supervisor's own cache stays off, so the stop starts no write of its own.
    config.settings.prompt_cache = false;
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.performance.set_host_performance_for_test(
        crate::host_performance::HostPerformance::test_provider(Box::new(TestHostProfile {
            events: events.clone(),
            fail: false,
        })),
    );
    // Nothing is started, so every stop below finds no pid.
    assert!(supervisor.primary.child.is_none());
    assert!(supervisor.approval.child.is_none());

    let lease = supervisor.performance.acquire_host_performance().unwrap();
    supervisor.performance.install_primary_lease(lease);
    assert_eq!(*events.lock_recover(), vec!["hold"]);
    supervisor.stop_child().unwrap();
    assert_eq!(
        *events.lock_recover(),
        vec!["hold", "release"],
        "the primary stop takes the lease and its drop releases the hold, pid or no pid"
    );

    // The same stop, with a prompt-cache write pending so the lease is parked instead of retired.
    let (pending, finish_write) = crate::prompt_cache::delayed_test_write(cache, b"checkpoint");
    supervisor.pending_prompt_cache_write = Some(pending);
    let lease = supervisor.performance.acquire_host_performance().unwrap();
    supervisor.performance.install_primary_lease(lease);
    assert_eq!(*events.lock_recover(), vec!["hold", "release", "hold"]);
    supervisor.stop_child().unwrap();
    supervisor.pending_prompt_cache_write = None;
    drop(finish_write);
    assert_eq!(
        *events.lock_recover(),
        vec!["hold", "release", "hold", "release"],
        "the parked lease is taken and dropped too: the write it waits for outlives no process"
    );

    // The sidecar's stop.
    let lease = supervisor.performance.acquire_host_performance().unwrap();
    supervisor.performance.install_sidecar_lease(lease);
    supervisor.stop_approval_child().unwrap();
    assert_eq!(
        *events.lock_recover(),
        vec!["hold", "release", "hold", "release", "hold", "release"],
        "the sidecar stop releases the hold it holds for a process that is not there"
    );
}

#[test]
fn host_performance_is_held_during_hooks_and_released_when_spawn_fails() {
    use crate::pre_start_hook::test_server::Server;
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let program = build_command(&config, &fallback_request(&config))
        .unwrap()
        .program;
    let events = Arc::new(Mutex::new(Vec::new()));
    let saw_hold = Arc::new(AtomicBool::new(false));
    let server = {
        let events = events.clone();
        let saw_hold = saw_hold.clone();
        Server::start(move |_| {
            saw_hold.store(*events.lock_recover() == vec!["hold"], Ordering::SeqCst);
            fs::remove_file(&program).unwrap();
            200
        })
    };
    config.settings.pre_start_hooks = vec![
        crate::config::PreStartHook::new(
            "guard-test".into(),
            server.url("/release"),
            Some(1000),
            vec![],
        )
        .unwrap(),
    ];
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.performance.set_host_performance_for_test(
        crate::host_performance::HostPerformance::test_provider(Box::new(TestHostProfile {
            events: events.clone(),
            fail: false,
        })),
    );
    let error = supervisor.start_fallback().unwrap_err();
    assert!(error.to_string().contains("spawn"), "{error}");
    assert!(saw_hold.load(Ordering::SeqCst));
    assert!(supervisor.primary.child.is_none());
    // The hold is handed back from a thread of its own: wait for it, as the switch test does.
    wait_until("the hold to be released", PATIENCE, || {
        events.lock_recover().len() >= 2
    });
    assert_eq!(*events.lock_recover(), vec!["hold", "release"]);
}
