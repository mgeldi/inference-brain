// A multi-slot launch is a worker pool, and the supervisor must
// not hand it the single-slot snapshot machinery.
mod slot_launch {
    use super::super::*;

    /// The argument line the fake server receives for the fallback model launched with
    /// `slot_args`, with hibernation enabled so conversation snapshots are eligible.
    fn fallback_launch_under_hibernation(slot_args: &[&str]) -> String {
        let temp = TempDir::new("supervisor");
        // The conversation archive refuses tmpfs, so it lives on disk, under the build directory.
        let disk = TempDir::new_in(&target_dir(), "slot-launch");
        let archive = disk.path().to_path_buf();
        let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        config.settings.default_port =
            Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
        config.settings.prompt_cache_dir = archive;
        config.settings.prompt_cache_writeback = false;
        for model in &mut config.models {
            if model.key == FALLBACK_MODEL_KEY {
                model.args.retain(|arg| arg != "--parallel" && arg != "-np");
                model
                    .args
                    .extend(slot_args.iter().map(|arg| arg.to_string()));
            }
        }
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
        let owner = Arc::new(Mutex::new(supervisor));
        let admission = owner.lock_recover().sleep.admission();
        let events = owner.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&owner, events, admission).unwrap();
        owner
            .lock_recover()
            .configure_gateway(gateway, &policy, temp.join("preferences.json"))
            .unwrap();
        owner.lock_recover().start_fallback().unwrap();
        wait_for_file_contains(&temp.join("fake.log"), "--port");
        let log = fs::read_to_string(temp.join("fake.log")).unwrap();
        owner.lock_recover().shutdown();
        log
    }

    #[test]
    fn a_multi_slot_launch_gets_no_slot_save_path() {
        for slot_args in [&["--parallel", "4"][..], &["-np", "2"][..]] {
            let log = fallback_launch_under_hibernation(slot_args);
            assert!(
                !log.contains("--slot-save-path"),
                "{slot_args:?}: a worker pool is never given the single-slot snapshot path: {log}"
            );
        }
    }

    #[test]
    fn a_single_slot_launch_still_gets_the_slot_save_path() {
        // One slot, none stated, and the auto spellings of llama.cpp (`-1`, a word): none states
        // more than one slot, so the conversation gate reads them as the cache does.
        for slot_args in [
            &["--parallel", "1"][..],
            &[][..],
            &["-np", "-1"][..],
            &["--parallel=-1"][..],
            &["--parallel", "auto"][..],
        ] {
            let log = fallback_launch_under_hibernation(slot_args);
            assert!(
                log.contains("--slot-save-path"),
                "{slot_args:?}: the control, so the multi-slot test can fail: {log}"
            );
        }
    }
}
