mod hibernation_lifecycle {
    use super::super::*;

    fn wait_ready(owner: &Arc<Mutex<Supervisor>>) {
        wait_for_describing(
            "the model to be ready with hibernation loaded",
            PATIENCE,
            || {
                let mut supervisor = owner.lock_recover();
                supervisor.refresh_hibernation_readiness();
                if supervisor.startup_is_ready()
                    && supervisor.sleep.phase() == crate::hibernation::Phase::Loaded
                {
                    Ok(())
                } else {
                    Err(supervisor.status_value().to_string())
                }
            },
        );
    }
    fn wait_quiet(admission: &crate::hibernation::Hibernation) {
        wait_until("no admitted request", PATIENCE, || {
            admission.snapshot()["admitted_requests"] == 0
        });
    }
    fn generate(port: u16, name: &str) -> serde_json::Value {
        let body = serde_json::json!({"messages":[{"role":"user","content":name}]}).to_string();
        let limits = crate::http_lite::Limits::new(Duration::from_secs(5), 1024 * 1024);
        let reply = crate::backend_http::post_json(
            Port::from(port),
            "/v1/chat/completions",
            body.as_bytes(),
            &limits,
        )
        .unwrap();
        serde_json::from_str(reply.text().unwrap()).unwrap()
    }
    #[test]
    fn public_request_wakes_exact_fake_model_restores_before_generation_and_retains_two_contexts() {
        let temp = TempDir::new("supervisor");
        // The conversation archive refuses tmpfs, so it lives on disk, under the build directory.
        let disk = TempDir::new_in(&target_dir(), "hibernation-native");
        let archive = disk.path().to_path_buf();
        let tape = temp.join("requests.log");
        let script=r#"#!/usr/bin/env python3
import http.server,json,pathlib,sys
args=sys.argv[1:]
def option(name): return args[args.index(name)+1]
root=pathlib.Path(option('--slot-save-path')); tape=pathlib.Path(TAPE)
context=''
def event(value):
    with tape.open('a') as f: f.write(value+'\n')
class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(self,*args): pass
    def reply(self,value):
        data=json.dumps(value).encode();self.send_response(200);self.send_header('Content-Length',str(len(data)));self.send_header('Connection','close');self.end_headers();self.wfile.write(data)
    def do_GET(self):
        if self.path=='/slots': self.reply([{'id':0,'is_processing':False}])
        elif self.path=='/health': self.reply({'status':'ok'})
        else: self.reply({})
    def do_POST(self):
        global context
        data=json.loads(self.rfile.read(int(self.headers.get('Content-Length',0))))
        if self.path.startswith('/slots/0?action=save'):
            path=root/data['filename'];path.write_bytes(context.encode());event('save');self.reply({'n_written':path.stat().st_size})
        elif self.path.startswith('/slots/0?action=restore'):
            path=root/data['filename'];context=path.read_text();event('restore');self.reply({'n_read':path.stat().st_size})
        else:
            current=json.dumps(data,sort_keys=True);reused=current==context;context=current;event('generate:'+str(reused));self.reply({'reused':reused})
server=http.server.ThreadingHTTPServer(('127.0.0.1',int(option('--port'))),Handler)
event('launch:'+option('--port'));print('main: starting the main loop...',file=sys.stderr,flush=True);print('srv  update_slots: all slots are idle',file=sys.stderr,flush=True)
server.serve_forever()
"#.replace("TAPE",&format!("{:?}",tape.display().to_string()));
        let mut config = config_with_fake_server(&temp, &script);
        let public = crate::test_ports::reserve_gateway_port_claimed(true);
        config.settings.default_port = Port::from(public);
        config.settings.prompt_cache = true;
        config.settings.prompt_cache_dir = archive;
        config.settings.prompt_cache_writeback = false;
        config.settings.prompt_cache_timeout_ms = 2_000;
        for model in &mut config.models {
            if model.key == FALLBACK_MODEL_KEY {
                model.args.retain(|arg| arg != "--parallel" && arg != "-np");
                model.args.extend(["--parallel".into(), "1".into()]);
            }
        }
        let clock = Arc::new(Mutex::new(Duration::ZERO));
        let reader = clock.clone();
        let policy = crate::hibernation_policy::HibernationPolicy {
            enabled: true,
            idle_minutes: 1,
            max_cache_bytes: 1024 * 1024,
            ..Default::default()
        };
        let mut supervisor = Supervisor::new(config, None);
        supervisor.lease.set_blind_wait_for_test(Duration::ZERO);
        supervisor.fake().on_release_sample(|_| None);
        supervisor.fake().on_free_mib(|| Ok(Mib::from(u64::MAX)));
        supervisor
            .sleep
            .set_admission_for_test(crate::hibernation::Hibernation::with_clock(
                policy.clone(),
                Arc::new(move || *reader.lock_recover()),
            ));
        let owner = Arc::new(Mutex::new(supervisor));
        let admission = owner.lock_recover().sleep.admission();
        let events = owner.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
        owner
            .lock_recover()
            .configure_gateway(gateway, &policy, temp.join("preferences.json"))
            .unwrap();
        owner.lock_recover().start_fallback().unwrap();
        wait_ready(&owner);
        *clock.lock_recover() = Duration::from_secs(60);
        owner.lock_recover().maintain_hibernation();
        assert_eq!(
            admission.phase(),
            crate::hibernation::Phase::Sleeping,
            "proven fresh empty launch must sleep without waiting for its first inference"
        );
        assert!(!generate(public, "A")["reused"].as_bool().unwrap());
        assert!(!generate(public, "B")["reused"].as_bool().unwrap());
        assert!(generate(public, "A")["reused"].as_bool().unwrap());
        let initial = owner.lock_recover().sleep.target().unwrap();
        assert_eq!(initial.command.port, Port::from(public));
        assert_ne!(
            owner.lock_recover().primary.backend_port,
            Some(Port::from(public))
        );
        wait_quiet(&admission);
        *clock.lock_recover() = Duration::from_secs(120);
        owner.lock_recover().maintain_hibernation();
        assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
        assert!(owner.lock_recover().primary.child.is_none());
        {
            let mut supervisor = owner.lock_recover();
            supervisor
                .wake_hibernated(admission.target().unwrap())
                .unwrap();
            assert_eq!(admission.phase(), crate::hibernation::Phase::Waking);
            let mut smaller = supervisor.sleep.policy();
            smaller.max_cache_bytes = 1;
            assert!(
                supervisor.set_hibernation_policy(&smaller).is_err(),
                "the selected snapshot must stay protected until restored readiness"
            );
        }
        assert!(generate(public, "A")["reused"].as_bool().unwrap());
        wait_ready(&owner);
        let current = admission.target().unwrap();
        assert_eq!(current.command.model_key, initial.command.model_key);
        assert_eq!(current.command.args, initial.command.args);
        assert_eq!(current.preset, initial.preset);
        assert!(
            owner
                .lock_recover()
                .sleep
                .conversation_cache()
                .unwrap()
                .usage()
                .contexts
                >= 2
        );
        let events = fs::read_to_string(&tape).unwrap();
        assert_eq!(
            events
                .lines()
                .filter(|line| line.starts_with("launch:"))
                .count(),
            3
        );
        assert!(events.ends_with("restore\ngenerate:True\n"), "{events}");
        wait_quiet(&admission);
        let restores_before = events.lines().filter(|line| *line == "restore").count();
        owner
            .lock_recover()
            .switch(
                LaunchRequest {
                    model: "dense-test".into(),
                    preset: "balanced".into(),
                    port: Some(Port::from(public)),
                    extra_args: vec!["--parallel".into(), "1".into()],
                },
                EventKind::Switched,
            )
            .unwrap();
        wait_ready(&owner);
        assert!(!generate(public, "worker")["reused"].as_bool().unwrap());
        wait_quiet(&admission);
        owner
            .lock_recover()
            .switch(
                LaunchRequest {
                    model: initial.command.model_key.clone(),
                    preset: initial.preset,
                    port: Some(Port::from(public)),
                    extra_args: vec![],
                },
                EventKind::Switched,
            )
            .unwrap();
        wait_ready(&owner);
        assert!(generate(public, "A")["reused"].as_bool().unwrap());
        let returned = fs::read_to_string(&tape).unwrap();
        assert_eq!(
            returned.lines().filter(|line| *line == "restore").count(),
            restores_before + 1,
            "parent return must restore once in readiness, not again in gateway: {returned}"
        );
        assert!(
            owner
                .lock_recover()
                .events_json()
                .contains("conversation_legacy_import")
        );
        wait_quiet(&admission);
        {
            let mut supervisor = owner.lock_recover();
            supervisor.sleep.set_archive_for_test(None);
            supervisor.sleep.set_archive_directory_for_test(None);
            // A directory that cannot be made, on any filesystem: it lies below a regular file. A
            // plain subdirectory of `temp` is unusable only while `TMPDIR` is a tmpfs, which the
            // archive refuses, and was usable, so this assertion failed, wherever it is on disk.
            let blocker = temp.write("unusable-default", b"a file, not a directory");
            supervisor.config.settings.prompt_cache_dir = blocker.join("archive");
            let policy = supervisor.sleep.policy();
            supervisor.set_hibernation_policy(&policy).unwrap();
            assert!(supervisor.sleep.conversation_cache().is_none());
            assert!(supervisor.sleep.retention_pending().is_some());
        }
        assert!(
            !generate(public, "valid despite different SSD export root")["reused"]
                .as_bool()
                .unwrap()
        );
        // The launch can no longer export into an accounted archive, so it sleeps as a backend
        // without an exporter: the default policy unloads it, to be reloaded cold.
        assert_eq!(
            admission.target().unwrap().restore_mode,
            crate::hibernation::RestoreMode::ColdReload
        );
        wait_quiet(&admission);
        *clock.lock_recover() = Duration::from_secs(180);
        owner.lock_recover().maintain_hibernation();
        assert!(owner.lock_recover().primary.child.is_none());
        assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
        owner.lock_recover().shutdown();
        drop(owner);
    }
    #[test]
    fn policy_quota_waits_for_parent_writeback_publication_before_pruning() {
        let temp = TempDir::new("supervisor");
        // On disk (the archive refuses tmpfs); the subdirectory is left for the product to create.
        let disk = TempDir::new_in(&target_dir(), "hibernation-policy");
        let archive = disk.join("archive");
        let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        config.settings.prompt_cache = true;
        config.settings.prompt_cache_dir = archive.clone();
        config.settings.prompt_cache_max_bytes = 1024 * 1024;
        let command = build_command(
            &config,
            &LaunchRequest {
                model: FALLBACK_MODEL_KEY.into(),
                preset: "balanced".into(),
                port: Some(Port::from(1)),
                // One slot: only such a launch exports its conversations.
                extra_args: vec!["--parallel".into(), "1".into()],
            },
        )
        .unwrap();
        let launch = crate::prompt_cache::prepare_conversations(
            config.prompt_cache_settings(),
            &crate::testkit::plan_of(&command),
        );
        let path = archive.join(crate::identity::state_file_name(FALLBACK_MODEL_KEY));
        let (pending, release) =
            crate::prompt_cache::delayed_test_write(launch, b"complete parent state");
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.pending_prompt_cache_write = Some(pending);
        supervisor
            .sleep
            .set_policy_path_for_test(temp.join("policy.json"));
        supervisor
            .sleep
            .set_archive_directory_for_test(Some(archive.clone()));
        supervisor.sleep.set_archive_for_test(Some(
            crate::conversation_cache::ConversationCache::new(
                archive,
                crate::conversation_cache::CacheLimits {
                    max_contexts: 4,
                    max_bytes: 1024 * 1024,
                },
            ),
        ));
        let (done, result) = mpsc::channel();
        let setter = std::thread::spawn(move || {
            let status =
                supervisor.set_hibernation_policy(&crate::hibernation_policy::HibernationPolicy {
                    enabled: true,
                    max_cache_bytes: 4,
                    max_contexts: 1,
                    ..Default::default()
                });
            done.send((supervisor, status)).unwrap();
        });
        assert!(result.recv_timeout(Duration::from_millis(50)).is_err());
        assert!(!path.exists());
        release.send(()).unwrap();
        let (supervisor, status) = result.recv_timeout(Duration::from_secs(3)).unwrap();
        setter.join().unwrap();
        assert!(status.is_ok());
        assert!(supervisor.pending_prompt_cache_write.is_none());
        assert!(
            !path.exists(),
            "new quota must prune only the completed publication"
        );
        assert_eq!(
            supervisor.sleep.conversation_cache().unwrap().usage().bytes,
            0
        );
        drop(supervisor);
    }
    #[test]
    fn failed_preferences_save_cannot_apply_quota_or_delete_owned_snapshots() {
        let temp = TempDir::new("supervisor");
        // On disk (the archive refuses tmpfs); the subdirectory is left for the product to create.
        let disk = TempDir::new_in(&target_dir(), "hibernation-policy-save");
        let archive = disk.join("archive");
        let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        config.settings.prompt_cache = true;
        config.settings.prompt_cache_dir = archive.clone();
        config.settings.prompt_cache_max_bytes = 1024 * 1024;
        let command = build_command(
            &config,
            &LaunchRequest {
                model: FALLBACK_MODEL_KEY.into(),
                preset: "balanced".into(),
                port: Some(Port::from(1)),
                // One slot: only such a launch exports its conversations.
                extra_args: vec!["--parallel".into(), "1".into()],
            },
        )
        .unwrap();
        let launch = crate::prompt_cache::prepare_conversations(
            config.prompt_cache_settings(),
            &crate::testkit::plan_of(&command),
        );
        let (pending, release) =
            crate::prompt_cache::delayed_test_write(launch, b"preserved snapshot");
        release.send(()).unwrap();
        assert_eq!(pending.finish(false).state, CacheState::Saved);
        let path = archive.join(crate::identity::state_file_name(FALLBACK_MODEL_KEY));
        let metadata = path.with_extension("state.json");
        let before = fs::read(&metadata).unwrap();
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor
            .sleep
            .set_policy_path_for_test(temp.path().to_path_buf());
        let failure =
            supervisor.set_hibernation_policy(&crate::hibernation_policy::HibernationPolicy {
                enabled: true,
                max_cache_bytes: 1,
                ..Default::default()
            });
        assert!(failure.is_err());
        assert!(!supervisor.sleep.policy().enabled);
        assert_eq!(fs::read(&path).unwrap(), b"preserved snapshot");
        assert_eq!(fs::read(metadata).unwrap(), before);
        assert_eq!(
            supervisor
                .sleep
                .conversation_cache()
                .unwrap()
                .usage()
                .contexts,
            1
        );
        supervisor
            .sleep
            .set_policy_path_for_test(temp.join("valid-policy.json"));
        let applied = supervisor
            .set_hibernation_policy(&crate::hibernation_policy::HibernationPolicy {
                enabled: true,
                max_cache_bytes: 1024 * 1024,
                ..Default::default()
            })
            .unwrap();
        assert!(supervisor.current_prompt_cache.is_none());
        assert_eq!(applied["cache_usage"]["contexts"], 1);
        assert_eq!(applied["cache_usage"]["enforcement"], "enforced");
        drop(supervisor);
    }
}

mod conversation_archive_phase {
    use super::super::*;

    #[test]
    fn a_warning_of_an_archive_operation_is_recorded_once_as_an_event() {
        let temp = TempDir::new("archive-warning");
        let mut supervisor = Supervisor::with_terminal_output(test_config(), None, false);
        supervisor.sleep.set_archive_for_test(Some(
            crate::conversation_cache::ConversationCache::new(
                temp.path().to_path_buf(),
                crate::conversation_cache::CacheLimits {
                    max_contexts: 1,
                    max_bytes: 1024,
                },
            ),
        ));

        let result: Result<(), SupervisorError> = supervisor.with_archive(|archive| {
            archive.push_warning_for_test("recording the export failed");
            Err(crate::prompt_cache::CacheError::Io(std::io::Error::other(
                "the capture itself failed",
            )))
        });
        let quiet: Result<(), SupervisorError> = supervisor.with_archive(|_| Ok(()));

        assert_eq!(result.unwrap_err().to_string(), "the capture itself failed");
        quiet.unwrap();
        let events: serde_json::Value = serde_json::from_str(&supervisor.events_json()).unwrap();
        let recorded: Vec<_> = events["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "conversation_capture_unrecorded")
            .collect();
        assert_eq!(recorded.len(), 1, "{recorded:?}");
        assert_eq!(recorded[0]["severity"], "warn");
        assert_eq!(recorded[0]["message"], "recording the export failed");
    }

    #[test]
    fn phase_bug_in_conversation_cache_returns_an_error_instead_of_panicking() {
        let mut supervisor = Supervisor::with_terminal_output(test_config(), None, false);
        assert!(supervisor.sleep.conversation_cache().is_none());

        let error = supervisor.sleep.archive_mut().err();

        assert!(
            matches!(error, Some(SupervisorError::ArchiveUninitialised)),
            "{error:?}"
        );
        assert_eq!(
            error.map(|error| error.to_string()).as_deref(),
            Some("conversation archive is not initialised")
        );
    }
}

/// An idle daemon (how the app starts it, after a Quit too) parks the model its endpoint
/// answers for, so the first request loads it instead of being refused as an explicit stop.
mod idle_park {
    use super::super::*;

    #[test]
    fn an_idle_start_parks_the_model_and_the_first_request_loads_it() {
        let temp = TempDir::new("supervisor-idle-park");
        let log = temp.join("fake.log");
        let mut config = config_with_fake_server(&temp, &ready_script(&log));
        let public = crate::test_ports::reserve_gateway_port_claimed(true);
        config.settings.default_port = Port::from(public);
        let request = crate::launcher::fallback_request(&config);

        let bare = Supervisor::new(config.clone(), None);
        assert!(
            !bare.park_idle(&request),
            "no gateway, no endpoint to park on"
        );

        let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let admission = owner.lock_recover().sleep.admission();
        let events = owner.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
        let policy = crate::hibernation_policy::HibernationPolicy::default();
        owner
            .lock_recover()
            .configure_gateway(gateway, &policy, temp.join("preferences.json"))
            .unwrap();
        assert!(owner.lock_recover().park_idle(&request));
        assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
        assert_eq!(admission.would_refuse(Port::from(public)), None);
        assert!(
            owner.lock_recover().primary.child.is_none(),
            "nothing loads at the start"
        );

        let first = admission.admit(Port::from(public)).unwrap();
        let target = first
            .claim_wake()
            .unwrap()
            .expect("the first request wakes it");
        assert_eq!(target.command.model_key, FALLBACK_MODEL_KEY);
        owner.lock_recover().wake_hibernated(target).unwrap();
        wait_for_file_contains(&log, "fake");
        assert!(
            owner.lock_recover().primary.child.is_some(),
            "the model loads"
        );
    }

    /// F3 (the colleague's upgrade): the default row could not start as it was set up, so an
    /// idle start parked nothing and the first request was refused. The fallback parks instead.
    #[test]
    fn an_idle_start_whose_model_cannot_be_planned_parks_the_fallback() {
        let temp = TempDir::new("supervisor-idle-park-fallback");
        let log = temp.join("fake.log");
        let mut config = config_with_fake_server(&temp, &ready_script(&log));
        let public = crate::test_ports::reserve_gateway_port_claimed(true);
        config.settings.default_port = Port::from(public);
        let unplannable = LaunchRequest {
            model: "a-row-that-cannot-start".to_owned(),
            ..crate::launcher::fallback_request(&config)
        };
        let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let admission = owner.lock_recover().sleep.admission();
        let events = owner.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
        let policy = crate::hibernation_policy::HibernationPolicy::default();
        owner
            .lock_recover()
            .configure_gateway(gateway, &policy, temp.join("preferences.json"))
            .unwrap();
        assert!(!owner.lock_recover().park_idle(&unplannable));
        assert!(owner.lock_recover().park_idle_or_fallback(&unplannable));
        let first = admission.admit(Port::from(public)).unwrap();
        let target = first
            .claim_wake()
            .unwrap()
            .expect("the first request wakes the fallback");
        assert_eq!(target.command.model_key, FALLBACK_MODEL_KEY);
    }
}

/// A launch that exits before it became ready is a start that failed. Under the default
/// `stay_stopped` policy the endpoint does not refuse every request until an explicit start: it
/// parks the fallback model, so the next request loads it as a wake does.
mod failed_load {
    use super::super::*;

    #[test]
    fn a_launch_that_exits_while_loading_parks_the_fallback_for_the_next_request() {
        let temp = TempDir::new("supervisor-failed-load");
        let mut config = config_with_fake_server(&temp, "#!/usr/bin/env bash\nexit 1\n");
        assert_eq!(
            config.settings.recovery_on_unexpected_exit,
            RecoveryPolicy::StayStopped
        );
        let public = crate::test_ports::reserve_gateway_port_claimed(true);
        config.settings.default_port = Port::from(public);
        let owner = Arc::new(Mutex::new(Supervisor::with_terminal_output(
            config, None, false,
        )));
        let admission = owner.lock_recover().sleep.admission();
        let events = owner.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
        let policy = crate::hibernation_policy::HibernationPolicy::default();
        owner
            .lock_recover()
            .configure_gateway(gateway, &policy, temp.join("preferences.json"))
            .unwrap();
        assert_ne!(
            FALLBACK_MODEL_KEY, "dense-test",
            "the failed row is not the fallback"
        );

        owner
            .lock_recover()
            .switch(
                LaunchRequest {
                    model: "dense-test".into(),
                    preset: "balanced".into(),
                    port: Some(Port::from(public)),
                    extra_args: Vec::new(),
                },
                EventKind::Started,
            )
            .unwrap();
        wait_until("the recovery of the failed load", PATIENCE, || {
            let mut supervisor = owner.lock_recover();
            supervisor.recover_exited_model("test");
            supervisor.recovery.record().is_some()
        });
        owner.lock_recover().maintain_hibernation();

        assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
        assert_eq!(
            admission.target().unwrap().command.model_key,
            FALLBACK_MODEL_KEY,
            "the fallback is parked in the failed launch's place"
        );
        assert_eq!(
            admission.would_refuse(Port::from(public)),
            None,
            "the port is not dead: the next request wakes the parked model"
        );
        assert!(
            owner.lock_recover().primary.child.is_none(),
            "nothing loads by itself"
        );
    }

    /// The native variant: the row that failed is the fallback itself (a raw line the engine
    /// refuses, applied with a restart). The port parks it rather than answering every request,
    /// one naming another model included, `model_unavailable` until a start by hand.
    #[test]
    fn a_failed_fallback_is_parked_so_the_port_still_routes() {
        let temp = TempDir::new("supervisor-failed-fallback");
        let mut config = config_with_fake_server(&temp, "#!/usr/bin/env bash\nexit 1\n");
        let public = crate::test_ports::reserve_gateway_port_claimed(true);
        config.settings.default_port = Port::from(public);
        let owner = Arc::new(Mutex::new(Supervisor::with_terminal_output(
            config, None, false,
        )));
        let admission = owner.lock_recover().sleep.admission();
        let events = owner.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
        let policy = crate::hibernation_policy::HibernationPolicy::default();
        owner
            .lock_recover()
            .configure_gateway(gateway, &policy, temp.join("preferences.json"))
            .unwrap();

        owner
            .lock_recover()
            .switch(
                LaunchRequest {
                    model: FALLBACK_MODEL_KEY.into(),
                    preset: "balanced".into(),
                    port: Some(Port::from(public)),
                    extra_args: Vec::new(),
                },
                EventKind::Started,
            )
            .unwrap();
        wait_until("the recovery of the failed load", PATIENCE, || {
            let mut supervisor = owner.lock_recover();
            supervisor.recover_exited_model("test");
            supervisor.recovery.record().is_some()
        });
        owner.lock_recover().maintain_hibernation();

        assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
        assert_eq!(
            admission.target().unwrap().command.model_key,
            FALLBACK_MODEL_KEY
        );
        assert_eq!(
            admission.would_refuse(Port::from(public)),
            None,
            "the port is not dead: a request naming another model switches from the sleep"
        );
    }
}
