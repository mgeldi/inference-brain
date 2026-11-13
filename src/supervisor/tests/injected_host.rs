//! The supervisor asks its injected `Host` for processes and device memory, never the machine
//! the tests run on.

use super::fake_host::HostCall;
use super::*;

#[test]
fn supervisor_uses_the_injected_host() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    // The outgoing model held 20 GiB and 40 GiB are free: the release gate is satisfied by the
    // first read, but it has to ask the host for it.
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    supervisor.start_fallback().unwrap();
    let pid = supervisor
        .current_pids()
        .0
        .expect("the fallback is running");
    let scope = supervisor.primary.scope();
    let smi_spawns = crate::gpu::host_nvidia_smi_spawns();

    supervisor.stop_primary_and_approval().unwrap();

    let calls = supervisor.fake().calls();
    let position = |wanted: HostCall| calls.iter().position(|call| *call == wanted);
    let sampled = position(HostCall::ReleaseSample { pid }).expect("held memory sampled");
    let terminated = position(HostCall::Terminate { pid, scope }).expect("the child torn down");
    // The start read the free memory too, for the baseline of the model's share; the release gate
    // reads it again after the teardown.
    let polled = calls
        .iter()
        .rposition(|call| *call == HostCall::FreeMib)
        .expect("the release gate read the free memory");
    assert!(
        sampled < terminated && terminated < polled,
        "sample, then terminate, then wait for the memory: {calls:?}"
    );
    assert_eq!(
        crate::gpu::host_nvidia_smi_spawns(),
        smi_spawns,
        "the stop asked the machine's GPU instead of the injected host"
    );
}

#[test]
fn a_supervisor_on_the_injected_host_asks_it_whether_a_lease_holder_runs() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    // Our own pid is alive on any machine; only the injected host can say it is gone.
    supervisor.fake().on_holder_alive(|_, _| false);
    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();

    supervisor.maintain_gpu_lease("test");

    assert!(supervisor.fake().calls().contains(&HostCall::HolderAlive {
        pid: Pid::from(std::process::id())
    }));
    assert!(
        !supervisor.release_gpu_lease(&grant.lease_id),
        "the lease of a holder the host reports gone was ended by the watchdog"
    );
}
