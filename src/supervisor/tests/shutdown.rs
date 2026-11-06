mod backend_shutdown {
    use super::super::*;

    /// The backend's side of a native shutdown: accepts the slot save, then the unload, which it
    /// answers as `accepted` says. The unload ends it.
    fn serve_native_shutdown(listener: &TcpListener, cache_dir: &Path, pid: Pid, accepted: bool) {
        let mut saved = false;
        let unload_reply = if accepted {
            (200, r#"{"status":"unloaded"}"#)
        } else {
            (409, r#"{"status":"busy"}"#)
        };
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let (request, body) =
                read_request_line_and_body(&mut BufReader::new(socket.try_clone().unwrap()));
            let unload = request.starts_with("POST /unload ");
            let (status, response) = if request.starts_with("POST /slots/0?action=save ") {
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                fs::write(cache_dir.join(body["filename"].as_str().unwrap()), [0; 16]).unwrap();
                saved = true;
                (200, r#"{"n_written":16}"#)
            } else if unload {
                assert!(
                    saved,
                    "the parked conversation must be saved before native QUIT"
                );
                assert!(
                    process_is_alive(pid.get()),
                    "group termination must follow native unload"
                );
                assert_eq!(body, b"{}");
                unload_reply
            } else {
                (200, "{}")
            };
            write!(
                socket,
                "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
            if unload {
                break;
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn learned_profile_shutdown_saves_before_unload_and_always_terminates_owned_group() {
        for accepted in [true, false] {
            let temp = TempDir::new("supervisor");
            let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
            config.settings.default_port = Port::from(unused_loopback_port());
            config.settings.prompt_cache = true;
            config.settings.prompt_cache_dir = temp.join("slot-cache");
            config.settings.prompt_cache_timeout_ms = 2_000;
            let port = config.settings.default_port;
            let cache_dir = config.settings.prompt_cache_dir.clone();
            let mut supervisor = Supervisor::with_terminal_output(config, None, false);
            supervisor.start_fallback().unwrap();
            wait_for_status(&mut supervisor, "\"startup\":{\"state\":\"ready\"");
            let pid = supervisor.current_pids().0.unwrap();
            // The CPU fixture owns a real process group and supplies Strata's
            // learned-profile shutdown capability without launching a GPU engine.
            supervisor.primary.backend = Some(BackendKind::Strata);
            let mut launch = supervisor.primary.launch.clone().unwrap();
            launch.backend = BackendKind::Strata;
            launch.args.extend([
                "--expert-profile-save".into(),
                cache_dir
                    .join("expert-profiles/parent.experts")
                    .display()
                    .to_string(),
            ]);
            // The shutdown reads the plan of the launch, so the edited launch is installed as a
            // whole: its command and its plan together.
            supervisor.set_current_launch_for_test(launch);

            let listener = TcpListener::bind(("127.0.0.1", port.get())).unwrap();
            let server = std::thread::spawn(move || {
                serve_native_shutdown(&listener, &cache_dir, pid, accepted)
            });
            supervisor.stop_child().unwrap();
            server.join().unwrap();
            assert!(
                !process_is_alive(pid.get()),
                "HTTP failures must still terminate the owned group"
            );
            assert_eq!(supervisor.current_pids().0, None);
            let events: serde_json::Value =
                serde_json::from_str(&supervisor.events_json()).unwrap();
            let events = events["events"].as_array().unwrap();
            let saved = events
                .iter()
                .position(|event| event["kind"] == "prompt_cache_saved")
                .unwrap();
            let shutdown = events
                .iter()
                .position(|event| event["kind"] == "backend_shutdown")
                .unwrap();
            let stopped = events
                .iter()
                .position(|event| event["kind"] == "model_stopped")
                .unwrap();
            assert!(saved < shutdown && shutdown < stopped);
            assert_eq!(
                events[shutdown]["severity"],
                if accepted { "info" } else { "warn" }
            );
        }
    }
}

mod shutdown_failures {
    use super::super::*;

    fn events(supervisor: &Supervisor) -> Vec<serde_json::Value> {
        let events: serde_json::Value = serde_json::from_str(&supervisor.events_json()).unwrap();
        events["events"].as_array().unwrap().clone()
    }

    #[test]
    fn shutdown_records_a_stop_failure_event() {
        let mut supervisor = Supervisor::with_terminal_output(test_config(), None, false);
        // A cache restore that never finishes makes the stop give up after its grace period.
        let progress = Arc::new(Mutex::new(crate::readiness::StartupProgress::new()));
        assert!(progress.lock_recover().begin_cache_restore());
        supervisor.primary.startup = Some(progress);

        let failures = supervisor.shutdown();

        assert!(
            matches!(
                failures.as_slice(),
                [StopFailure::Model(SupervisorError::CacheRestoreUnfinished)]
            ),
            "the caller gets the failure, the event log dies with the process: {failures:?}"
        );
        let events = events(&supervisor);
        let failure = events
            .iter()
            .find(|event| event["kind"] == "shutdown_stop_failed")
            .expect("the failed stop is an event");
        assert_eq!(failure["severity"], "error");
        let message = failure["message"].as_str().unwrap();
        assert!(
            message.contains("prompt cache restore did not finish before stop deadline"),
            "{message}"
        );
        assert_eq!(supervisor.last_event, LastEvent::of(EventKind::Shutdown));
    }

    #[test]
    fn a_clean_shutdown_records_no_stop_failure() {
        let mut supervisor = Supervisor::with_terminal_output(test_config(), None, false);

        assert!(supervisor.shutdown().is_empty());

        assert!(
            events(&supervisor)
                .iter()
                .all(|event| event["kind"] != "shutdown_stop_failed")
        );
    }

    #[test]
    fn a_last_model_file_that_cannot_be_removed_is_recorded() {
        let temp = TempDir::new("last-model-stuck");
        let path = temp.join("last-model");
        // A directory with content: `remove_file` fails with something other than NotFound.
        temp.write("last-model/keep.txt", b"x");
        let supervisor = Supervisor::with_terminal_output(test_config(), Some(path.clone()), false);

        supervisor.forget_last_model_file();

        let events = events(&supervisor);
        let failure = events
            .iter()
            .find(|event| event["kind"] == "last_model_remove_failed")
            .expect("the failed removal is an event");
        assert_eq!(failure["severity"], "warn");
        assert!(
            failure["message"]
                .as_str()
                .unwrap()
                .contains(&format!("remove remembered model {}", path.display()))
        );
    }

    #[test]
    fn forgetting_a_last_model_file_that_is_already_gone_is_silent() {
        let temp = TempDir::new("last-model-gone");
        let present = temp.join("present");
        std::fs::write(&present, "dense-test\n").unwrap();
        let supervisor =
            Supervisor::with_terminal_output(test_config(), Some(present.clone()), false);

        supervisor.forget_last_model_file();
        supervisor.forget_last_model_file();

        assert!(!present.exists());
        assert!(
            events(&supervisor)
                .iter()
                .all(|event| event["kind"] != "last_model_remove_failed")
        );
    }
}
