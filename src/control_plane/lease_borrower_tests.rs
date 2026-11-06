//! The board's processes in the document a client reads, while the card is lent: the observer
//! marks each process that belongs to a lease holder (`lease_holder`), so the borrower's engine and
//! speech process are the loan and not "other apps". The holder here is this test process and the
//! borrower's process is a child it starts itself; the sample is the NVML shape of a board, with
//! no card of the machine asked.

use super::protocol_golden_tests::synthetic_host;
use super::*;
use crate::context_probe::ContextProbeManager;
use crate::testkit::TempDir;
use crate::testkit::backend::config_with_fake_server;
use crate::units::Mib;
use serde_json::Value;

const SILENT_SERVER: &str = "#!/usr/bin/env bash\nexec sleep 60\n";

fn board(processes: Vec<(Pid, Mib)>) -> crate::platform::gpu::nvml::NvmlSample {
    crate::platform::gpu::nvml::NvmlSample {
        index: 0,
        name: "Synthetic test GPU".to_owned(),
        gpu_util: 0,
        mem_util: 0,
        mem_total_mib: Mib::from(32_768),
        mem_used_mib: Mib::from(26_954),
        mem_free_mib: Mib::from(5_814),
        temperature_c: 35,
        power_draw_w: 30.0,
        power_limit_w: 200.0,
        graphics_clock_mhz: None,
        memory_clock_mhz: None,
        throttle_mask: None,
        energy_mj: None,
        processes,
    }
}

/// The `processes` of what `GET /gpu` answers, as `(pid, lease_holder)`.
fn served_holders(plane: &ControlPlane) -> Vec<(u64, Option<String>)> {
    let (code, body) = plane.read("/gpu").expect("the route exists");
    assert_eq!(code, 200);
    let document: Value = serde_json::from_str(&body).expect("the daemon answers JSON");
    document["processes"]
        .as_array()
        .expect("an NVML board lists its processes")
        .iter()
        .map(|process| {
            (
                process["pid"].as_u64().unwrap(),
                process
                    .get("lease_holder")
                    .map(|holder| holder.as_str().unwrap().to_owned()),
            )
        })
        .collect()
}

#[test]
fn the_children_of_a_lease_holder_are_served_as_its_loan() {
    let dir = TempDir::new("lb1-borrower");
    let supervisor = Arc::new(Mutex::new(Supervisor::with_host(
        config_with_fake_server(&dir, SILENT_SERVER),
        None,
        false,
        None,
        synthetic_host(),
    )));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    supervisor
        .lock_recover()
        .acquire_gpu_lease("jarvis-brain", Pid::from(std::process::id()), None)
        .expect("a stopped daemon lends the card");
    let mut engine = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let engine_pid = Pid::from(engine.id());
    let probe = ContextProbeManager::new(dir.join("probes"));

    plane.observe_with_gpu(
        &supervisor,
        &probe,
        observation::Sensors {
            sample_gpu: |model, approval| {
                crate::gpu::nvml_snapshot_dto(
                    board(vec![
                        (engine_pid, Mib::from(21_268)),
                        (Pid::from(1), Mib::from(512)),
                    ]),
                    model,
                    approval,
                )
            },
            read_energy_mj: || None,
            fetch_slots: |_, _| Err(crate::http_lite::HttpError::Connect("no backend".into())),
        },
    );
    let served = served_holders(&plane);

    engine.kill().unwrap();
    engine.wait().unwrap();
    assert_eq!(
        served,
        vec![
            (u64::from(engine_pid.get()), Some("jarvis-brain".to_owned())),
            (1, None)
        ]
    );
}
