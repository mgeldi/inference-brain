//! When the card counts as in someone's hands, which is what keeps an engine probe from starting
//! a device runtime next to a model: a lent card, a context probe, and the model of a lease that
//! is waiting to come back, at which point no process and no lease exist.
use super::*;

#[test]
fn the_card_is_in_use_from_the_lease_until_the_model_it_took_is_back() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    assert!(
        !supervisor.lease.gpu_in_use(),
        "a serving model is no lease"
    );

    let grant = supervisor
        .acquire_gpu_lease("training", Pid::from(std::process::id()), None)
        .unwrap();
    assert!(supervisor.lease.gpu_in_use(), "the card is lent");

    supervisor.release_gpu_lease(&grant.lease_id);
    // No lease and no process: only the reload that waits for the card to settle is left.
    assert!(supervisor.primary.child.is_none());
    assert_eq!(supervisor.current_pids(), (None, None));
    assert!(supervisor.lease.leases_empty());
    assert!(
        supervisor.lease.gpu_in_use(),
        "a probe must not start while the lease's model is about to be reloaded"
    );

    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(10));
    assert!(supervisor.primary.child.is_some(), "the lease resumed it");
    assert!(!supervisor.lease.gpu_in_use(), "the reload is done");
    wait_for_launches(&log, 2);
}

#[test]
fn a_reload_the_user_cancels_frees_the_card_for_probes() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let grant = supervisor
        .acquire_gpu_lease("training", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&grant.lease_id);
    assert!(supervisor.lease.gpu_in_use());

    supervisor.unload_outcome().unwrap();

    assert!(
        !supervisor.lease.gpu_in_use(),
        "nothing is coming back any more"
    );
}
