mod writeback_pipeline {
    use super::super::*;

    fn fixture(temp: &TempDir) -> (Config, crate::prompt_cache::CacheLaunch, PathBuf) {
        let mut config = test_config_with_fake_ninfer(temp);
        config.settings.default_port = Port::from(crate::test_ports::reserve_port());
        config.settings.prompt_cache = true;
        config.settings.prompt_cache_max_entries = 1;
        config.settings.prompt_cache_max_bytes = 1024 * 1024;
        config.settings.prompt_cache_dir = temp.join("owned-cache");
        let command = build_command(
            &config,
            &LaunchRequest {
                model: FALLBACK_MODEL_KEY.into(),
                preset: "balanced".into(),
                port: Some(config.settings.default_port),
                extra_args: vec![],
            },
        )
        .unwrap();
        let launch = crate::prompt_cache::prepare(
            config.prompt_cache_settings(),
            &crate::testkit::plan_of(&command),
        );
        let path = config
            .settings
            .prompt_cache_dir
            .join(crate::identity::state_file_name(FALLBACK_MODEL_KEY));
        (config, launch, path)
    }

    /// Reads the whole zero-body `GET /health` off `stream`. Closing with the GET still unread
    /// sends TCP RST, so the one-shot reply must come after it.
    fn consume_health_request(stream: &mut std::net::TcpStream) {
        let mut reader = BufReader::new(stream);
        let mut request = String::new();
        assert!(reader.read_line(&mut request).unwrap() > 0);
        assert!(request.starts_with("GET /health HTTP/1.1"), "{request}");
        loop {
            let mut header = String::new();
            assert!(reader.read_line(&mut header).unwrap() > 0);
            if header == "\r\n" {
                break;
            }
        }
    }

    #[test]
    fn cache_disabled_ninfer_startup_does_not_wait_for_parent_writeback() {
        let temp = TempDir::new("supervisor");
        let (config, launch, path) = fixture(&temp);
        let (pending, release) = crate::prompt_cache::delayed_test_write(launch, b"parent state");
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.pending_prompt_cache_write = Some(pending);
        supervisor
            .switch(
                LaunchRequest {
                    model: "ninfer-test".into(),
                    preset: "balanced".into(),
                    port: None,
                    extra_args: vec![],
                },
                EventKind::Switched,
            )
            .unwrap();
        wait_for_file_contains(&temp.join("fake-ninfer.log"), "fake-ninfer");
        let listener =
            TcpListener::bind(("127.0.0.1", supervisor.primary.backend_port.unwrap().get()))
                .unwrap();
        let health = std::thread::spawn(move || {
            use std::io::Write;
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            consume_health_request(&mut stream);
            let body = "{}";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        wait_until("worker warm readiness", PATIENCE, || {
            supervisor.startup_is_ready()
        });
        assert!(
            supervisor.startup_is_ready(),
            "worker warm readiness must not wait for parent durability; startup={:?}",
            supervisor
                .primary
                .startup
                .as_ref()
                .unwrap()
                .lock_recover()
                .snapshot()
        );
        health.join().unwrap();
        assert!(supervisor.primary.child.is_some());
        assert!(supervisor.current_prompt_cache.is_none());
        assert!(
            supervisor
                .pending_prompt_cache_write
                .as_ref()
                .is_some_and(|pending| !pending.finished())
        );
        assert!(!path.exists(), "RAM capture is not a durable cache hit");
        release.send(()).unwrap();
        supervisor.finish_prompt_cache_write(true);
        assert_eq!(fs::read(path).unwrap(), b"parent state");
        assert!(supervisor.events_json().contains("prompt_cache_saved"));
        supervisor.shutdown();
    }

    #[test]
    fn parent_return_waits_for_commit_before_new_policy_maintains_cache() {
        let temp = TempDir::new("supervisor");
        let (mut config, launch, path) = fixture(&temp);
        let (pending, release) =
            crate::prompt_cache::delayed_test_write(launch, b"captured parent state");
        // This replacement policy would delete the entry during prepare. The
        // writer uses its captured old policy and must finish before that happens.
        config.settings.prompt_cache_max_entries = 0;
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.pending_prompt_cache_write = Some(pending);
        let (done, result) = std::sync::mpsc::channel();
        let starter = std::thread::spawn(move || {
            supervisor.start_fallback().unwrap();
            done.send(supervisor).unwrap();
        });
        assert!(result.recv_timeout(Duration::from_millis(100)).is_err());
        assert!(
            !temp.join("fake.log").exists(),
            "parent cannot spawn before the write barrier"
        );
        release.send(()).unwrap();
        let mut supervisor = result.recv_timeout(Duration::from_secs(5)).unwrap();
        starter.join().unwrap();
        assert!(supervisor.pending_prompt_cache_write.is_none());
        assert!(
            !path.exists(),
            "new policy prunes after old-policy publication"
        );
        assert!(supervisor.events_json().contains("prompt_cache_saved"));
        supervisor.shutdown();
    }

    #[test]
    fn shutdown_cancels_and_joins_the_parent_writer_without_publishing_partial_state() {
        let temp = TempDir::new("supervisor");
        let (config, launch, path) = fixture(&temp);
        fs::write(&path, b"old valid state").unwrap();
        let (pending, _release) = crate::prompt_cache::delayed_test_write(launch, b"new state");
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.pending_prompt_cache_write = Some(pending);
        supervisor.shutdown();
        assert!(supervisor.pending_prompt_cache_write.is_none());
        assert_eq!(fs::read(path).unwrap(), b"old valid state");
        let events = supervisor.events_json();
        assert!(events.contains("prompt_cache_saved"));
        assert!(events.contains("cancelled"));
    }
    #[test]
    fn staged_switch_with_unknown_gpu_release_preserves_capture_and_refuses_replacement() {
        let temp = TempDir::new("supervisor");
        let (config, launch, path) = fixture(&temp);
        let staged = crate::prompt_cache::test_staged_capture(launch, b"fresh captured parent");
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.primary.model = Some(FALLBACK_MODEL_KEY.into());
        supervisor
            .lease
            .record_pending_release(Some((Mib::from(1000), Mib::from(10000))));
        supervisor.fake().on_free_mib(|| {
            Err(GpuError::Failed(
                "temporary telemetry failure after capture".into(),
            ))
        });
        let error = supervisor
            .finish_staged_stop(staged, true, None)
            .unwrap_err();
        assert!(error.to_string().contains("replacement not started"));
        assert!(supervisor.primary.child.is_none());
        assert!(supervisor.recovery.passed_stop_point());
        assert!(
            supervisor.recovery.has_unresolved_release(),
            "this release failure must suppress automatic fallback GPU loading"
        );
        assert_eq!(fs::read(path).unwrap(), b"fresh captured parent");
        let events = supervisor.events_json();
        assert!(events.contains("prompt_cache_saved"));
        assert!(events.contains("prompt_cache_release_unconfirmed"));
        assert!(!temp.join("fake-ninfer.log").exists());
    }
    #[test]
    fn unconfirmed_native_host_release_discards_owned_capture_and_keeps_old_durable_parent() {
        use std::os::unix::process::CommandExt;
        let temp = TempDir::new("supervisor");
        let (config, launch, path) = fixture(&temp);
        fs::write(&path, b"previous durable parent").unwrap();
        let staged = crate::prompt_cache::test_staged_capture(launch, b"fresh parent capture");
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.primary.model = Some(FALLBACK_MODEL_KEY.into());
        supervisor
            .lease
            .record_pending_release(Some((Mib::from(0), Mib::from(0))));
        let result = supervisor.finish_staged_stop(staged, false, Some(Pid::from(child.id())));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(result.is_err());
        assert!(supervisor.recovery.has_unresolved_release());
        assert!(supervisor.pending_prompt_cache_write.is_none());
        assert_eq!(fs::read(path).unwrap(), b"previous durable parent");
        assert!(
            supervisor
                .events_json()
                .contains("native host release unconfirmed")
        );
        assert!(!temp.join("fake-ninfer.log").exists());
    }
    #[test]
    fn failed_staged_release_blocks_the_next_request_until_the_original_gpu_baseline_returns() {
        let temp = TempDir::new("supervisor");
        let (config, launch, path) = fixture(&temp);
        let staged =
            crate::prompt_cache::test_staged_capture(launch, b"fresh parent before failure");
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.primary.model = Some(FALLBACK_MODEL_KEY.into());
        supervisor
            .lease
            .record_pending_release(Some((Mib::from(1000), Mib::from(10000))));
        supervisor
            .fake()
            .on_free_mib(|| Err(GpuError::Failed("temporary telemetry failure".into())));
        assert!(supervisor.finish_staged_stop(staged, true, None).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"fresh parent before failure");
        let request = || LaunchRequest {
            model: "ninfer-test".into(),
            preset: "balanced".into(),
            port: None,
            extra_args: vec![],
        };
        let second = supervisor.switch(request(), EventKind::Switched);
        if second.is_ok() {
            supervisor.shutdown();
        }
        assert!(
            second.is_err(),
            "a second request must not bypass unresolved staged release"
        );
        assert!(supervisor.primary.child.is_none());
        assert!(!temp.join("fake-ninfer.log").exists());
        assert_eq!(fs::read(&path).unwrap(), b"fresh parent before failure");
        assert!(
            supervisor.start_fallback().is_err(),
            "a fallback retry must preserve the same release obligation"
        );
        assert!(!temp.join("fake.log").exists());
        supervisor.fake().on_free_mib(|| Ok(Mib::from(11000)));
        supervisor.switch(request(), EventKind::Switched).unwrap();
        wait_for_file_contains(&temp.join("fake-ninfer.log"), "fake-ninfer");
        assert!(
            supervisor.primary.child.is_some(),
            "confirmed recovery can start the worker"
        );
        assert!(!supervisor.recovery.has_unresolved_release());
        supervisor.shutdown();
    }
    #[test]
    fn unresolved_host_group_blocks_primary_and_approval_retries_until_it_exits() {
        use std::os::unix::process::CommandExt;
        let temp = TempDir::new("supervisor");
        let (mut config, launch, path) = fixture(&temp);
        config.settings.approval_model = Some("ninfer-test".into());
        config.settings.approval_preset = "balanced".into();
        config.settings.approval_port = config.settings.default_port;
        fs::write(&path, b"previous durable parent").unwrap();
        let staged = crate::prompt_cache::test_staged_capture(launch, b"owned transient capture");
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.primary.model = Some(FALLBACK_MODEL_KEY.into());
        supervisor
            .lease
            .record_pending_release(Some((Mib::from(0), Mib::from(0))));
        assert!(
            supervisor
                .finish_staged_stop(staged, false, Some(Pid::from(child.id())))
                .is_err()
        );
        let request = || LaunchRequest {
            model: "ninfer-test".into(),
            preset: "balanced".into(),
            port: None,
            extra_args: vec![],
        };
        let blocked = supervisor.switch(request(), EventKind::Switched);
        let approval = supervisor.start_approval_sidecar(EventKind::Switched);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(blocked.is_err());
        assert!(
            approval.unwrap_err().to_string().contains("unconfirmed"),
            "approval retries must reach the persistent release gate"
        );
        assert!(supervisor.primary.child.is_none());
        assert!(supervisor.approval.child.is_none());
        assert!(!temp.join("fake-ninfer.log").exists());
        assert_eq!(fs::read(&path).unwrap(), b"previous durable parent");
        supervisor.switch(request(), EventKind::Switched).unwrap();
        wait_for_file_contains(&temp.join("fake-ninfer.log"), "fake-ninfer");
        assert!(!supervisor.recovery.has_unresolved_release());
        supervisor.shutdown();
    }
}
