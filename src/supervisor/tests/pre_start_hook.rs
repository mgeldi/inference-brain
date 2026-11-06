mod pre_start_hooks {
    // Pre-start hooks run inside the production start path against a real fake
    // model process and a loopback HTTP tenant.
    use super::super as tests;
    use super::super::super::*;
    use crate::config::PreStartHook;
    use crate::pre_start_hook::test_server::Server;
    use std::sync::atomic::AtomicBool;

    const OTHER_MODEL: &str = "dense-test";

    fn hook(url: String, timeout_ms: u64, skip: &[&str]) -> PreStartHook {
        PreStartHook::new(
            "tenant".to_string(),
            url,
            Some(timeout_ms),
            skip.iter().map(|key| key.to_string()).collect(),
        )
        .unwrap()
    }

    fn request(model: &str) -> LaunchRequest {
        LaunchRequest {
            model: model.to_string(),
            preset: "balanced".to_string(),
            port: Some(Port::from(0)),
            extra_args: Vec::new(),
        }
    }

    fn supervisor_with_hooks(temp: &tests::TempDir, hooks: Vec<PreStartHook>) -> Supervisor {
        let mut config =
            tests::config_with_fake_server(temp, &tests::ready_script(&temp.join("fake.log")));
        config.settings.pre_start_hooks = hooks;
        Supervisor::with_terminal_output(config, None, false)
    }

    fn hook_events(supervisor: &Supervisor) -> Vec<serde_json::Value> {
        let events: serde_json::Value = serde_json::from_str(&supervisor.events_json()).unwrap();
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| {
                event["kind"]
                    .as_str()
                    .is_some_and(|kind| kind.starts_with("pre_start_hook"))
            })
            .cloned()
            .collect()
    }

    /// Alive and not yet signalled into a zombie: it has not been stopped.
    fn process_running(pid: u32) -> bool {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| stat.rsplit(')').next().map(str::to_owned))
            .is_some_and(|tail| !tail.trim_start().starts_with(['Z', 'X']))
    }

    fn bodies(server: &Server) -> Vec<serde_json::Value> {
        server
            .requests()
            .iter()
            .map(|received| serde_json::from_str(&received.body).unwrap())
            .collect()
    }

    /// A tenant that, whenever the hook calls it, notes whether the recorded old process is alive.
    fn liveness_probe_server(
        old_pid: &Arc<Mutex<Option<u32>>>,
        alive_at_hook: &Arc<AtomicBool>,
    ) -> Server {
        let old_pid = Arc::clone(old_pid);
        let alive_at_hook = Arc::clone(alive_at_hook);
        Server::start(move |_| {
            // The initial start has no old process; only the switch records one.
            let recorded = *old_pid.lock_recover();
            if let Some(pid) = recorded {
                alive_at_hook.store(process_running(pid), Ordering::SeqCst);
            }
            200
        })
    }

    #[test]
    fn the_hook_runs_before_the_running_model_is_stopped() {
        let temp = tests::TempDir::new("supervisor");
        let old_pid = Arc::new(Mutex::new(None::<u32>));
        let alive_at_hook = Arc::new(AtomicBool::new(false));
        let server = liveness_probe_server(&old_pid, &alive_at_hook);
        let mut supervisor = supervisor_with_hooks(
            &temp,
            vec![hook(server.url("/api/gpu/release"), 5_000, &[])],
        );
        supervisor.start_fallback().unwrap();
        // The initial start also ran the hook; only the switch below is under test.
        let initial = server.requests().len();
        let pid = supervisor.current_pids().0.unwrap();
        *old_pid.lock_recover() = Some(pid.get());

        supervisor
            .switch(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();

        assert!(
            alive_at_hook.load(Ordering::SeqCst),
            "the old model must still be running when the hook is called"
        );
        assert_ne!(supervisor.current_pids().0, Some(pid));
        let bodies = bodies(&server);
        assert_eq!(bodies.len(), initial + 1);
        let body = bodies.last().unwrap();
        assert_eq!(body["requested_model"], OTHER_MODEL);
        assert_eq!(body["reason"], "switch");
        let generation = supervisor.transition.lock_recover().generation;
        assert_eq!(body["generation"], generation);
        let events = hook_events(&supervisor);
        let last = events.last().unwrap();
        assert_eq!(last["kind"], "pre_start_hook");
        assert_eq!(last["model"], OTHER_MODEL);
        assert!(last["duration_ms"].is_number());
        assert!(last["message"].as_str().unwrap().contains("tenant"));
        supervisor.shutdown();
    }

    #[test]
    fn skip_models_start_without_calling_the_hook() {
        let temp = tests::TempDir::new("supervisor");
        let server = Server::start(|_| 200);
        let mut supervisor = supervisor_with_hooks(
            &temp,
            vec![hook(server.url("/release"), 5_000, &[OTHER_MODEL])],
        );

        supervisor
            .switch(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();

        assert!(server.requests().is_empty());
        assert!(hook_events(&supervisor).is_empty());
        assert_eq!(supervisor.primary.model.as_deref(), Some(OTHER_MODEL));
        supervisor.shutdown();
    }

    #[test]
    fn a_refused_connection_is_success_and_does_not_wait() {
        let temp = tests::TempDir::new("supervisor");
        let port = tests::unused_loopback_port();
        let mut supervisor = supervisor_with_hooks(
            &temp,
            vec![hook(
                format!("http://127.0.0.1:{port}/release"),
                20_000,
                &[],
            )],
        );

        supervisor
            .switch(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();

        let events = hook_events(&supervisor);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["kind"], "pre_start_hook");
        assert_eq!(events[0]["severity"], "info");
        assert!(
            events[0]["message"]
                .as_str()
                .unwrap()
                .contains("not running")
        );
        assert!(events[0]["duration_ms"].as_u64().unwrap() < 2_000);
        assert_eq!(supervisor.primary.model.as_deref(), Some(OTHER_MODEL));
        supervisor.shutdown();
    }

    #[test]
    fn a_failing_tenant_is_reported_and_the_start_continues() {
        let temp = tests::TempDir::new("supervisor");
        let server = Server::start(|_| 500);
        let mut supervisor =
            supervisor_with_hooks(&temp, vec![hook(server.url("/release"), 5_000, &[])]);

        supervisor
            .switch(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();

        let events = hook_events(&supervisor);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["kind"], "pre_start_hook_failed");
        assert_eq!(events[0]["severity"], "warn");
        assert!(events[0]["message"].as_str().unwrap().contains("HTTP 500"));
        assert_eq!(supervisor.primary.model.as_deref(), Some(OTHER_MODEL));
        assert!(supervisor.current_pids().0.is_some());
        supervisor.shutdown();
    }

    #[test]
    fn a_slow_tenant_delays_the_start_by_at_most_its_timeout() {
        let temp = tests::TempDir::new("supervisor");
        let server = Server::start(|_| {
            std::thread::sleep(Duration::from_millis(2_000));
            200
        });
        let mut supervisor =
            supervisor_with_hooks(&temp, vec![hook(server.url("/release"), 300, &[])]);

        supervisor
            .switch(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();

        let events = hook_events(&supervisor);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["kind"], "pre_start_hook_failed");
        assert!(events[0]["duration_ms"].as_u64().unwrap() < 1_500);
        assert_eq!(supervisor.primary.model.as_deref(), Some(OTHER_MODEL));
        supervisor.shutdown();
    }

    #[test]
    fn every_start_path_reports_its_reason() {
        let temp = tests::TempDir::new("supervisor");
        let server = Server::start(|_| 200);
        let mut supervisor =
            supervisor_with_hooks(&temp, vec![hook(server.url("/release"), 5_000, &[])]);

        supervisor
            .start_outcome(request(OTHER_MODEL), EventKind::DefaultStarted)
            .unwrap();
        supervisor.restart_outcome().unwrap();
        supervisor.select_fallback_outcome().unwrap();
        supervisor
            .switch(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();
        supervisor.stop_primary_and_approval().unwrap();
        supervisor
            .start_built_command(
                build_command(&supervisor.config, &request(OTHER_MODEL)).unwrap(),
                "balanced".to_string(),
                None,
                EventKind::Recovered,
            )
            .unwrap();

        let reasons = bodies(&server)
            .iter()
            .map(|body| body["reason"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            reasons,
            ["start", "restart", "fallback", "switch", "recover"]
        );
        supervisor.shutdown();
    }

    #[test]
    fn a_launch_failure_after_the_stop_calls_the_hook_again_for_the_fallback() {
        let temp = tests::TempDir::new("supervisor");
        let server = Server::start(|_| 200);
        let mut config =
            tests::config_with_fake_server(&temp, &tests::ready_script(&temp.join("fake.log")));
        let program = temp.join("unspawnable-backend");
        tests::write_fake_server(&program, "#!/no-such-interpreter-for-inference-test\n");
        tests::set_model_backend_program(&mut config, OTHER_MODEL, program);
        config.settings.pre_start_hooks = vec![hook(server.url("/release"), 5_000, &[])];
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);

        let outcome = supervisor
            .switch_outcome(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();

        assert!(outcome.fallback_cause.is_some());
        let received = bodies(&server);
        assert_eq!(received.len(), 2);
        assert_eq!(received[0]["requested_model"], OTHER_MODEL);
        assert_eq!(received[0]["reason"], "switch");
        assert_eq!(received[1]["requested_model"], outcome.active_model);
        assert_eq!(received[1]["reason"], "fallback");
        supervisor.shutdown();
    }

    #[test]
    fn requests_rejected_before_the_stop_never_reach_the_tenant() {
        let temp = tests::TempDir::new("supervisor");
        let server = Server::start(|_| 200);
        let mut supervisor =
            supervisor_with_hooks(&temp, vec![hook(server.url("/release"), 5_000, &[])]);
        supervisor.start_fallback().unwrap();
        let before = server.requests().len();
        let pid = supervisor.current_pids().0;
        let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut conflicting = request(OTHER_MODEL);
        conflicting.port = Some(Port::from(occupied.local_addr().unwrap().port()));

        assert!(
            supervisor
                .switch_outcome(request("no-such-model"), EventKind::Switched)
                .is_err()
        );
        assert!(
            supervisor
                .switch_outcome(conflicting, EventKind::Switched)
                .is_err()
        );

        assert_eq!(server.requests().len(), before);
        assert_eq!(supervisor.current_pids().0, pid);
        supervisor.shutdown();
    }

    #[test]
    fn no_configured_hook_changes_nothing() {
        let temp = tests::TempDir::new("supervisor");
        let mut supervisor = supervisor_with_hooks(&temp, Vec::new());

        supervisor
            .switch(request(OTHER_MODEL), EventKind::Switched)
            .unwrap();

        assert!(hook_events(&supervisor).is_empty());
        supervisor.shutdown();
    }
}
