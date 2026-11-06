//! What a model holds on the card is what its whole family holds. Strata's workers put
//! themselves into process groups of their own, so the allocation of a model belongs to a
//! process that is not in the model's group: `GET /gpu` named no memory for the model, a lease
//! and an unload freed "0 MiB", and every switch away from it warned of memory it did not know it
//! had. The fixtures are a model server whose worker leads a group of its own (the process
//! group alone never finds it), rows that name the worker as the holder, and an `nvidia-smi` that
//! says the same.

use super::*;
use crate::testkit::backend::write_fake_server;
use crate::testkit::{TempDir, leader_with_escapee};
use serde_json::Value;

/// The model server and its worker, ended with the fixture.
struct Model {
    leader: std::process::Child,
    worker: Pid,
}

impl Model {
    fn start() -> Self {
        let (leader, worker) = leader_with_escapee("", "");
        let model = Self {
            leader,
            worker: Pid::from(worker),
        };
        assert_ne!(
            crate::platform::process::family(model.worker),
            Some(model.pid()),
            "the worker is in a process group of its own"
        );
        model
    }

    fn pid(&self) -> Pid {
        Pid::from(self.leader.id())
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        // best effort: the worker may be gone already
        let _ = crate::platform::process::signal_pid(
            self.worker,
            crate::platform::process::Scope::Process,
            crate::platform::process::Signal::Kill,
        );
        crate::platform::process::kill_and_reap(&mut self.leader);
    }
}

fn row(pid: Pid, used_memory_mib: u32) -> ProcessRow {
    ProcessRow {
        pid,
        used_memory_mib,
    }
}

/// An NVML board sample that has `apps` on it.
fn board(apps: Vec<ProcessRow>) -> GpuSample {
    GpuSample {
        gpu: parse_gpu_row(
            "0, NVIDIA GeForce RTX 5090, 25, 3, 32607, 2290, 30317, 40, 26.1, 480.00",
        )
        .unwrap(),
        apps,
        source: SampleSource::Nvml,
    }
}

fn served(sample: &GpuSample, model: Pid) -> Value {
    serde_json::from_str(&to_json(&sample_dto(
        sample,
        Some(model),
        None,
        false,
        None,
    )))
    .unwrap()
}

#[test]
fn the_memory_of_a_worker_in_a_group_of_its_own_is_the_models() {
    let model = Model::start();
    let apps = [
        row(model.worker, 28_000),
        row(Pid::from(std::process::id()), 700),
    ];

    assert_eq!(memory_for_pid(&apps, Some(model.pid())), Some(28_000));
}

#[test]
fn what_the_model_and_its_worker_hold_is_added_up() {
    let model = Model::start();
    let apps = [row(model.pid(), 300), row(model.worker, 28_000)];

    assert_eq!(memory_for_pid(&apps, Some(model.pid())), Some(28_300));
}

#[test]
fn the_memory_of_a_stranger_is_not_the_models() {
    let model = Model::start();
    let apps = [
        row(Pid::from(std::process::id()), 700),
        row(Pid::from(1), 500),
    ];

    assert_eq!(memory_for_pid(&apps, Some(model.pid())), None);
}

#[test]
fn gpu_names_the_workers_memory_as_the_models() {
    let model = Model::start();
    let sample = board(vec![
        row(model.worker, 28_000),
        row(Pid::from(std::process::id()), 700),
    ]);

    let document = served(&sample, model.pid());

    assert_eq!(document["model_memory_mib"], 28_000);
    let processes = document["processes"].as_array().unwrap();
    assert_eq!(processes[0]["pid"], model.worker.get());
    assert_eq!(processes[0]["is_model"], true);
    assert_eq!(processes[1]["is_model"], false);
}

/// An `nvidia-smi` that lists `holders` as the processes holding device memory and `free` MiB
/// free.
fn nvidia_smi(temp: &TempDir, holders: &[(Pid, u64)], free: u64) -> std::path::PathBuf {
    let rows: String = holders
        .iter()
        .map(|(pid, used)| format!("echo '{pid}, {used}'\n"))
        .collect();
    let program = temp.join("nvidia-smi");
    write_fake_server(
        &program,
        &format!(
            "#!/usr/bin/env bash\ncase \"$*\" in\n*compute-apps*) {rows};;\n*memory.free*) echo {free};;\nesac\n"
        ),
    );
    program
}

#[test]
fn a_lease_and_an_unload_free_what_the_workers_held() {
    let temp = TempDir::new("gpu-family");
    let model = Model::start();
    let program = nvidia_smi(
        &temp,
        &[(model.worker, 28_000), (Pid::from(std::process::id()), 700)],
        300,
    );

    let sample = release_sample_at(program.as_os_str(), model.pid());

    assert_eq!(
        sample,
        Some((Mib::from(300), Mib::from(28_000))),
        "free before the stop, and what the model held: the workers' memory"
    );
}

#[test]
fn a_model_that_holds_nothing_has_held_zero_and_a_card_that_cannot_be_read_is_unknown() {
    let temp = TempDir::new("gpu-family");
    let model = Model::start();
    let idle = nvidia_smi(&temp, &[(Pid::from(std::process::id()), 700)], 300);

    assert_eq!(
        release_sample_at(idle.as_os_str(), model.pid()),
        Some((Mib::from(300), Mib::from(0)))
    );
    assert_eq!(
        release_sample_at(temp.join("no-such-smi").as_os_str(), model.pid()),
        None
    );
}
