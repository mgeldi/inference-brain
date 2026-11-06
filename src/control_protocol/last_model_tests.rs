//! A switch or a start that has happened is not undone by a last-model file that cannot be
//! written: the request answers 200 and the failure becomes a daemon event.
use super::{ConnectionContext, dispatch};
use crate::context_probe::ContextProbeManager;
use crate::control_plane::ControlPlane;
use crate::gpu::GpuCollector;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

struct Fixture {
    _temp: TempDir,
    launches: PathBuf,
    last_model: PathBuf,
    supervisor: Arc<Mutex<Supervisor>>,
    context: ConnectionContext,
}

impl Fixture {
    /// A daemon around a fake backend, remembering its model at `last_model` (relative to the
    /// temporary directory).
    fn new(label: &str, last_model: &str) -> Self {
        let temp = TempDir::new(label);
        let launches = temp.join("launches");
        let config = config_with_fake_server(&temp, &ready_script(&launches));
        let last_model = temp.join(last_model);
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            config,
            Some(last_model.clone()),
        )));
        let gpu = Arc::new(GpuCollector::new());
        let context_probe = Arc::new(ContextProbeManager::new(PathBuf::from(
            "unused-probe-output",
        )));
        let control = ControlPlane::start(
            Arc::clone(&supervisor),
            Arc::clone(&gpu),
            Arc::clone(&context_probe),
            None,
            Arc::new(AtomicBool::new(false)),
        );
        let context = ConnectionContext {
            control,
            supervisor: Arc::clone(&supervisor),
            request_history: Arc::new(Mutex::new(RequestHistory::new(8))),
            gpu,
            context_probe,
            config_path: None,
            last_model_file: Some(last_model.clone()),
            shutdown_requested: None,
            terminal_output: false,
        };
        Self {
            _temp: temp,
            launches,
            last_model,
            supervisor,
            context,
        }
    }

    fn post(&self, path: &str, body: &str) -> serde_json::Value {
        let (status, reply) = dispatch(&self.context, "POST", path, body);
        assert_eq!(status, 200, "{reply}");
        serde_json::from_str(&reply).unwrap()
    }

    fn wait_for_launch(&self) {
        wait_until("the fake backend to be launched", PATIENCE, || {
            self.launches.exists()
        });
    }

    fn events(&self) -> serde_json::Value {
        serde_json::from_str(&self.supervisor.lock_recover().events_json()).unwrap()
    }

    fn write_failures(&self) -> Vec<serde_json::Value> {
        self.events()["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "last_model_write_failed")
            .cloned()
            .collect()
    }
}

/// A path below a regular file: no directory can be made for it.
fn unwritable(file: &str) -> String {
    format!("{file}/last-model")
}

fn blocked_fixture(label: &str) -> Fixture {
    let fixture = Fixture::new(label, &unwritable("not-a-directory"));
    std::fs::write(
        Path::new(fixture.last_model.parent().unwrap()),
        b"in the way",
    )
    .unwrap();
    fixture
}

#[test]
fn switch_succeeds_when_the_last_model_file_cannot_be_written() {
    let fixture = blocked_fixture("last-model-switch");

    let reply = fixture.post("/switch", r#"{"model":"dense-test"}"#);

    assert_eq!(reply["active_model"], "dense-test");
    assert!(!fixture.last_model.exists());
    let failures = fixture.write_failures();
    assert_eq!(failures.len(), 1, "{:?}", fixture.events());
    assert_eq!(failures[0]["severity"], "warn");
    assert_eq!(failures[0]["model"], "dense-test");
    assert!(
        failures[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("write remembered model")),
        "{failures:?}"
    );
    fixture.wait_for_launch();
}

#[test]
fn start_succeeds_when_the_last_model_file_cannot_be_written() {
    let fixture = blocked_fixture("last-model-start");

    let reply = fixture.post("/start", "");

    assert_eq!(reply["ok"], true);
    assert!(!fixture.last_model.exists());
    assert_eq!(fixture.write_failures().len(), 1);
    fixture.wait_for_launch();
}

#[test]
fn a_switch_remembers_its_model_without_an_event() {
    let fixture = Fixture::new("last-model-remembered", "state/last-model");

    fixture.post("/switch", r#"{"model":"dense-test"}"#);

    assert_eq!(
        std::fs::read_to_string(&fixture.last_model).unwrap(),
        "dense-test\n"
    );
    assert!(fixture.write_failures().is_empty());
    fixture.wait_for_launch();
}
