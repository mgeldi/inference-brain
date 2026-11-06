use super::*;

#[test]
fn near_full_gpu_lease_resumes_with_observed_headroom() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(256), Mib::from(31_000))));
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let grant = supervisor
        .acquire_gpu_lease("training", Pid::from(std::process::id()), None)
        .unwrap();
    assert_eq!(grant.freed_mib, Mib::from(31_000));
    supervisor.release_gpu_lease(&grant.lease_id);
    assert_eq!(
        supervisor.status_value()["lease"]["resume"]["need_mib"],
        31_256
    );
    supervisor.fake().on_free_mib(|| Ok(Mib::from(31_256)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(9));
    assert!(
        supervisor.primary.child.is_none(),
        "ten stable seconds are required"
    );
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(10));
    assert!(supervisor.primary.child.is_some());
    wait_for_launches(&log, 2);
}

#[test]
fn near_full_gpu_lease_reborrow_preserves_original_budget() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(256), Mib::from(31_000))));
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let first = supervisor
        .acquire_gpu_lease("job-1", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&first.lease_id);
    let second = supervisor
        .acquire_gpu_lease("job-2", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&second.lease_id);
    assert_eq!(
        supervisor.status_value()["lease"]["resume"]["need_mib"],
        31_256
    );
    supervisor.fake().on_free_mib(|| Ok(Mib::from(31_256)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(9));
    assert!(supervisor.primary.child.is_none());
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(10));
    assert!(supervisor.primary.child.is_some());
    wait_for_launches(&log, 2);
}

/// Whether any process still belongs to group `pgid`: a signal-0 probe of the whole group.
fn group_is_gone(pgid: u32) -> bool {
    !crate::platform::process::group_alive(Pid::from(pgid))
}

#[test]
fn a_lease_stops_the_whole_model_group_at_once() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let leader = supervisor
        .primary
        .child
        .as_ref()
        .expect("model started")
        .id();
    assert!(!group_is_gone(leader), "the fake model is running");

    let started = Instant::now();
    supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();

    // The fake ends in `sleep 60`. A stop that never signals it only returns once that sleep
    // has run out, and the group is then gone too: both bounds are needed to see the skip.
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "stopping the model took {:?}: it was waited for, not signalled",
        started.elapsed()
    );
    wait_until(
        "the model's whole process group to be gone",
        Duration::from_secs(5),
        || group_is_gone(leader),
    );
}

#[test]
fn a_lease_cycle_never_reads_the_host_gpu() {
    let spawns_before = crate::gpu::host_nvidia_smi_spawns();
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let started = Instant::now();

    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&grant.lease_id);
    supervisor.maintain_gpu_lease_at("test", Instant::now());

    // A lease test that falls through to the real `nvidia-smi` waits out the whole
    // `GPU_RELEASE_DEADLINE` (60 s) on any host whose card is busy, and passes on one whose
    // card is free: its length then depends on what else the machine is running.
    assert_eq!(
        crate::gpu::host_nvidia_smi_spawns(),
        spawns_before,
        "the lease fixtures must stub every device-memory read"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "a lease cycle took {:?}",
        started.elapsed()
    );
}
