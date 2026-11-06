mod cache_restore {
    // Real slot HTTP calls with delayed restoration exercise the warm-readiness boundary.
    use super::super as tests;
    use super::super::super::*;
    use crate::prompt_cache::CacheState;
    use crate::protocol::status::StartupState;
    use crate::testkit::{PATIENCE, wait_for, wait_for_describing, wait_until};
    use std::io::Write;
    use std::net::TcpStream;
    use std::sync::mpsc;

    struct PendingRestore {
        supervisor: Supervisor,
        release: mpsc::Sender<()>,
        backend: JoinHandle<()>,
        port: u16,
    }

    fn wait_state(progress: &Arc<Mutex<StartupProgress>>, expected: StartupState) {
        wait_for_describing(&format!("the startup state {expected}"), PATIENCE, || {
            let state = progress.lock_recover().snapshot().state;
            if state == expected {
                Ok(())
            } else {
                Err(format!("the startup state was {state}"))
            }
        });
    }

    fn accept_request(listener: &TcpListener) -> (TcpStream, String, serde_json::Value) {
        listener.set_nonblocking(true).unwrap();
        let mut stream = wait_for("the slot fixture's request", PATIENCE, || {
            match listener.accept() {
                Ok((stream, _)) => Some(stream),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => None,
                Err(error) => panic!("slot fixture did not receive its request: {error}"),
            }
        });
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        let mut length = 0;
        loop {
            let mut header = String::new();
            assert!(reader.read_line(&mut header).unwrap() > 0);
            if header == "\r\n" {
                break;
            }
            if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse::<usize>().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let json = if body.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        };
        (stream, request, json)
    }

    fn respond(mut stream: TcpStream, body: &str) {
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }

    /// Answers the slot fixture's requests until the save arrives, writing the state file it
    /// asks for; the metrics samples that come before it get an empty answer.
    fn serve_until_save(listener: &TcpListener, cache_dir: &std::path::Path) {
        loop {
            let (stream, request, body) = accept_request(listener);
            if request.starts_with("POST /slots/0?action=save") {
                fs::write(
                    cache_dir.join(body["filename"].as_str().unwrap()),
                    [1; 4096],
                )
                .unwrap();
                respond(stream, r#"{"n_written":4096}"#);
                return;
            }
            assert!(
                request.starts_with("GET /metrics"),
                "unexpected request: {request}"
            );
            respond(stream, "{}");
        }
    }

    fn start_blocked_restore(temp: &tests::TempDir, restore_succeeds: bool) -> PendingRestore {
        let gate = temp.join("ready-gate");
        let script = format!(
            "#!/bin/sh\nwhile [ ! -f '{}' ]; do sleep 0.01; done\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nexec sleep 60\n",
            gate.display()
        );
        let mut config = tests::config_with_fake_server(temp, &script);
        let port = crate::test_ports::reserve_port();
        config.settings.default_port = Port::from(port);
        config.settings.prompt_cache = true;
        config.settings.prompt_cache_timeout_ms = 3_000;
        config.settings.prompt_cache_dir = temp.join("slot-cache");
        let cache_dir = config.settings.prompt_cache_dir.clone();
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.start_fallback().unwrap();
        fs::write(&gate, "ready").unwrap();
        wait_state(
            supervisor.primary.startup.as_ref().unwrap(),
            StartupState::Ready,
        );

        // Saving runs through the production stop path and creates real cache state
        // plus metadata for the captured runtime/model identity.
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let saver = std::thread::spawn(move || serve_until_save(&listener, &cache_dir));
        supervisor.stop_child().unwrap();
        saver.join().unwrap();
        assert!(supervisor.events_json().contains("state=saved"));
        fs::remove_file(&gate).unwrap();
        supervisor.start_fallback().unwrap();
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let (seen_tx, seen_rx) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let backend = std::thread::spawn(move || {
            let (stream, request, body) = accept_request(&listener);
            assert!(
                request.starts_with("POST /slots/0?action=restore"),
                "unexpected request: {request}"
            );
            assert!(body["filename"].as_str().unwrap().ends_with(".state"));
            seen_tx.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(3)).unwrap();
            if restore_succeeds {
                respond(stream, r#"{"n_read":4096}"#);
            } else {
                let mut stream = stream;
                stream.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            }
        });
        fs::write(gate, "ready").unwrap();
        seen_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        wait_state(
            supervisor.primary.startup.as_ref().unwrap(),
            StartupState::RestoringCache,
        );
        assert_eq!(
            supervisor.transition_handle().lock_recover().phase,
            TransitionPhase::RestoringCache
        );
        PendingRestore {
            supervisor,
            release,
            backend,
            port,
        }
    }

    #[test]
    fn delayed_slot_restore_keeps_startup_and_transition_cold_until_response() {
        let temp = tests::TempDir::new("supervisor");
        let PendingRestore {
            mut supervisor,
            release,
            backend,
            ..
        } = start_blocked_restore(&temp, true);
        let progress = Arc::clone(supervisor.primary.startup.as_ref().unwrap());
        // negative assertion: bounded observation window
        std::thread::sleep(Duration::from_millis(50));
        assert!(!supervisor.startup_is_ready());
        assert_eq!(
            progress.lock_recover().snapshot().state,
            StartupState::RestoringCache
        );
        assert_eq!(
            supervisor.transition_handle().lock_recover().phase,
            TransitionPhase::RestoringCache
        );
        release.send(()).unwrap();
        backend.join().unwrap();
        wait_state(&progress, StartupState::Ready);
        assert_eq!(
            supervisor.transition_handle().lock_recover().phase,
            TransitionPhase::Ready
        );
        let snapshot = progress.lock_recover().snapshot();
        assert_eq!(
            snapshot.prompt_cache.as_ref().unwrap().state,
            CacheState::Restored
        );
        assert_eq!(snapshot.prompt_cache.as_ref().unwrap().bytes, 4096);
        supervisor.shutdown();
    }

    #[test]
    fn failed_slot_restore_records_the_error_and_serves_cold() {
        let temp = tests::TempDir::new("supervisor");
        let PendingRestore {
            mut supervisor,
            release,
            backend,
            ..
        } = start_blocked_restore(&temp, false);
        let pid = supervisor.current_pids().0;
        let progress = Arc::clone(supervisor.primary.startup.as_ref().unwrap());
        assert!(!supervisor.startup_is_ready());
        release.send(()).unwrap();
        backend.join().unwrap();
        wait_state(&progress, StartupState::Ready);
        assert_eq!(
            supervisor.transition_handle().lock_recover().phase,
            TransitionPhase::Ready
        );
        let snapshot = progress.lock_recover().snapshot();
        let cache = snapshot.prompt_cache.as_ref().unwrap();
        assert_eq!(cache.state, CacheState::Failed);
        assert!(cache.detail.as_deref().unwrap().contains("500"));
        assert_eq!(
            supervisor.current_pids().0,
            pid,
            "cache failure must keep the serving process"
        );
        assert!(supervisor.startup_is_ready());
        supervisor.shutdown();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn switch_on_reused_port_waits_for_the_previous_slot_restore() {
        let temp = tests::TempDir::new("supervisor");
        let PendingRestore {
            mut supervisor,
            release,
            backend,
            port,
        } = start_blocked_restore(&temp, true);
        let pid = supervisor.current_pids().0.unwrap();
        let progress = Arc::clone(supervisor.primary.startup.as_ref().unwrap());
        let transition = supervisor.transition_handle();
        let (done_tx, done_rx) = mpsc::channel();
        let switching = std::thread::spawn(move || {
            let result = supervisor.switch_outcome(
                LaunchRequest {
                    model: "dense-test".to_string(),
                    preset: "balanced".to_string(),
                    port: Some(Port::from(port)),
                    extra_args: Vec::new(),
                },
                EventKind::Switched,
            );
            done_tx.send(()).unwrap();
            (supervisor, result)
        });
        wait_until("the outgoing slot to start saving", PATIENCE, || {
            transition.lock_recover().phase == TransitionPhase::SavingCache
        });
        assert_eq!(
            transition.lock_recover().phase,
            TransitionPhase::SavingCache
        );
        assert!(
            tests::process_is_alive(pid.get()),
            "outgoing process must retain its port until restore completes"
        );
        assert!(
            done_rx.try_recv().is_err(),
            "replacement cannot spawn while restore owns the port"
        );
        release.send(()).unwrap();
        backend.join().unwrap();
        let (mut supervisor, result) = switching.join().unwrap();
        assert!(
            result.is_ok(),
            "replacement failed after restore completed: {result:?}"
        );
        assert_ne!(supervisor.current_pids().0, Some(pid));
        assert_eq!(supervisor.primary.backend_port, Some(Port::from(port)));
        assert!(!tests::process_is_alive(pid.get()));
        assert_eq!(
            progress.lock_recover().snapshot().state,
            StartupState::Cancelled,
            "old restore completion must not mark a retired launch ready"
        );
        wait_state(
            supervisor.primary.startup.as_ref().unwrap(),
            StartupState::Ready,
        );
        supervisor.shutdown();
    }
}
