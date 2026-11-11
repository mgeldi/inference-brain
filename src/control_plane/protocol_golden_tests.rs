//! Golden payloads of the control API's `/status` and `/models` (and, in `energy_goldens`, of the
//! energy routes), and of the two replies of a
//! switch the memory preflight had something to say about (`switch-preflight-blocked`, the `409`
//! that carries the code and the figures, and `switch-preflight-warning`, the success that carries
//! the line and the same figures): what a daemon in each of its situations answers, byte for byte
//! apart from key order and the values that vary between runs. The files under
//! `tests/fixtures/protocol/` are the contract that `dsh` and the other clients read; a change to
//! them is a change to the wire, so the tests compare the served document with the file and never
//! the other way round.
//!
//! The volatile values (process ids and start times, millisecond clocks, the temporary
//! directory) are replaced by fixed placeholders that keep the JSON type, so a `null` that
//! becomes a number, or a number that becomes a string, still shows. A volatile number must be
//! an unsigned integer as the daemon wrote it: the placeholder `0` would hide a `1.5` or a `-1`,
//! so [`normalize`] refuses them before it replaces anything. Regenerate the files from the code
//! with `cargo test --locked regenerate_protocol_goldens -- --ignored`, and read the diff.

use super::gpu_samples;
use super::*;
use crate::config::{Config, RecoveryPolicy, parse_config};
use crate::hibernation_policy::HibernationPolicy;
use crate::inference_gateway::{Auth, GatewayPorts, Limits};
use crate::launch::LaunchRequest;
use crate::launcher::preflight::{MemoryFacts, Preflight, PreflightVerdict};
use crate::protocol::error::PREFLIGHT_BLOCKED;
use crate::protocol::models::{Availability, ModelsDto};
use crate::protocol::preflight::PreflightFacts;
use crate::protocol::status::StatusDto;
use crate::supervisor::SwitchOutcome;
use crate::telemetry::EventKind;
use crate::testkit::backend::{config_with_fake_server, isolate_cache_dirs, write_fake_server};
use crate::testkit::{PATIENCE, TempDir, wait_for_describing, wait_until};
use crate::units::Port;
use std::fs;
// Shared with the plane's other test modules: a supervisor on this host reads no card of the machine.
pub(crate) use synthetic_host::synthetic_host;

/// The directory the golden files live in.
const GOLDEN_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/protocol");
const READY_SERVER: &str = "#!/usr/bin/env bash\necho 'main: starting the main loop...' >&2\n\
    echo 'srv  update_slots: all slots are idle' >&2\nexec sleep 60\n";
const SILENT_SERVER: &str = "#!/usr/bin/env bash\nexec sleep 60\n";

/// Keys whose number varies between runs; the value becomes `0`. The daemon writes each as an
/// unsigned integer, and [`normalize`] insists on it.
const VOLATILE_NUMBERS: [&str; 11] = [
    "pid",
    "pid_start_time",
    "elapsed_ms",
    "main_loop_ms",
    "slots_idle_ms",
    "ready_ms",
    "since_ms",
    "stable_ms",
    "idle_ms",
    "duration_ms",
    "at_ms",
];
/// Keys whose string is a path of this machine; the value becomes `<key>`.
const MACHINE_PATHS: [&str; 5] = [
    "log_dir",
    "last_crash_log_dir",
    "catalog_path",
    "local_config_path",
    "user_catalog_path",
];
/// Keys of `startup.progress` that exist only where the host can tell how much the process has
/// read (`/proc/<pid>/io`); they are removed, so the golden holds on every host.
const HOST_READS: [&str; 2] = ["read_bytes", "read_bytes_per_s"];

/// Replaces the values that vary between runs and machines by placeholders of the same type,
/// and drops what only some hosts report. A volatile number that is not an unsigned integer
/// fails here, on the daemon's own bytes: the placeholder would hide the difference.
fn normalize(value: &mut Value, root: &str) {
    match value {
        Value::Object(map) => {
            let is_profile = map.contains_key("label") && map.contains_key("source");
            for (key, child) in map.iter_mut() {
                if key == "progress"
                    && let Value::Object(progress) = child
                {
                    progress.retain(|name, _| !HOST_READS.contains(&name.as_str()));
                }
                if VOLATILE_NUMBERS.contains(&key.as_str()) && child.is_number() {
                    assert!(
                        child.is_u64(),
                        "`{key}` must be an unsigned integer on the wire, got {child}"
                    );
                    *child = json!(0);
                } else if (MACHINE_PATHS.contains(&key.as_str()) || (is_profile && key == "id"))
                    && child.is_string()
                {
                    *child = json!(format!("<{key}>"));
                } else {
                    normalize(child, root);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| normalize(item, root)),
        Value::String(text) => *text = text.replace(root, "<tmp>"),
        _ => {}
    }
}

/// A daemon's control plane over a supervisor, read the way a client reads it. The supervisor runs
/// on a synthetic host (`synthetic_host`), so no golden reads the GPU of the machine.
struct Served {
    supervisor: Arc<Mutex<Supervisor>>,
    plane: Arc<ControlPlane>,
    /// Last on purpose: stopping the supervisor writes below it.
    dir: TempDir,
}

impl Served {
    fn start(config: Config, dir: TempDir) -> Self {
        Self::start_logging(config, dir, None)
    }

    /// The same, with the raw logs and the crash bundles kept in `log_dir`.
    ///
    /// The daemon runs on a catalog of three files: the catalog, its machine overlay beside it and
    /// the user catalog of the host (`/status` names all three, and the golden pins the shape of a
    /// filled path). No golden mutates the catalog, so the plane never reads the files back.
    fn start_logging(config: Config, dir: TempDir, log_dir: Option<PathBuf>) -> Self {
        let mut config = config;
        config.local_config_path = Some(dir.join("inference-brain.local.toml"));
        config.user_catalog_path = Some(dir.join("config-home/inference-brain/catalog.toml"));
        let catalog = dir.join("inference-brain.models.toml");
        let supervisor = Arc::new(Mutex::new(Supervisor::with_host(
            config,
            None,
            false,
            log_dir,
            synthetic_host(),
        )));
        // The machine's memory of the `host` part is the system's own reading. A golden plane states
        // none, as it states no CPU meter and no system memory: every byte a golden compares belongs
        // to the fixture, on every machine that runs it.
        let (plane, _receiver) = ControlPlane::build(
            &supervisor,
            Some(catalog),
            Arc::new(AtomicBool::new(false)),
            None,
            super::host_memory_tests::fixed(None, None),
        );
        Self {
            supervisor,
            plane,
            dir,
        }
    }

    /// A supervisor over the fake server `script`, with `adjust` applied to its catalog first.
    fn with_server(script: &str, adjust: impl FnOnce(&mut Config)) -> Self {
        let dir = TempDir::new("protocol-golden");
        let mut config = config_with_fake_server(&dir, script);
        adjust(&mut config);
        Self::start(config, dir)
    }

    fn read(&self, path: &str) -> Value {
        self.plane.publish(&self.supervisor);
        let (code, body) = self.plane.read(path).expect("the route exists");
        assert_eq!(code, 200, "{body}");
        serde_json::from_str(&body).expect("the daemon answers JSON")
    }

    /// The served `/status` once `settled` holds for it.
    fn status_when(&self, what: &str, settled: impl Fn(&Value) -> bool) -> Value {
        wait_for_describing(what, PATIENCE, || {
            let status = self.read("/status");
            if settled(&status) {
                Ok(status)
            } else {
                Err(status.to_string())
            }
        })
    }

    fn ready_status(&self) -> Value {
        self.status_when("the model to be ready", |status| {
            status["startup"]["state"] == "ready" && status["transition"]["phase"] == "ready"
        })
    }

    fn normalized(&self, mut document: Value) -> Value {
        normalize(&mut document, &self.dir.path().display().to_string());
        document
    }
}

/// A daemon that has not started a model.
fn idle_status() -> Value {
    let idle = Served::with_server(READY_SERVER, |_| {});
    idle.normalized(idle.read("/status"))
}

/// A daemon whose model has been spawned and has printed nothing yet.
fn loading_status() -> Value {
    let loading = Served::with_server(SILENT_SERVER, |_| {});
    loading.supervisor.lock_recover().start_fallback().unwrap();
    let status = loading.status_when("the model to start loading", |status| {
        status["startup"]["state"] == "starting" && status["transition"]["phase"] == "loading"
    });
    loading.normalized(status)
}

fn ready_status() -> Value {
    let ready = Served::with_server(READY_SERVER, |_| {});
    ready.supervisor.lock_recover().start_fallback().unwrap();
    ready.normalized(ready.ready_status())
}

/// A model that printed nothing until its readiness deadline passed.
fn failed_status() -> Value {
    let failed = Served::with_server(SILENT_SERVER, |config| {
        config.settings.readiness_timeout_ms = Some(20);
    });
    failed.supervisor.lock_recover().start_fallback().unwrap();
    let status = failed.status_when("the readiness deadline to pass", |status| {
        status["startup"]["state"] == "failed" && status["transition"]["phase"] == "failed"
    });
    failed.normalized(status)
}

/// A ready model, then a GPU lease taken (`.0`), then returned while the card settles (`.1`).
fn lease_statuses() -> (Value, Value) {
    let lent = Served::with_server(READY_SERVER, |_| {});
    lent.supervisor.lock_recover().start_fallback().unwrap();
    lent.ready_status();
    let grant = lent
        .supervisor
        .lock_recover()
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    let held = lent.normalized(lent.read("/status"));
    assert!(
        lent.supervisor
            .lock_recover()
            .release_gpu_lease(&grant.lease_id)
    );
    (held, lent.normalized(lent.read("/status")))
}

/// A ready model with its approval sidecar ready beside it.
fn approval_status() -> Value {
    let approval = Served::with_server(READY_SERVER, |config| {
        config.settings.approval_model = Some("dense-test".to_string());
    });
    approval.supervisor.lock_recover().start_fallback().unwrap();
    approval.ready_status();
    approval
        .supervisor
        .lock_recover()
        .maintain_approval_sidecar("test");
    let status = approval.status_when("the approval sidecar to be ready", |status| {
        status["approval"]["startup"]["state"] == "ready"
    });
    approval.normalized(status)
}

/// The model the recovery gives up on: its server dies at once, the fallback's stays up.
const CRASHING_SERVER: &str = "#!/usr/bin/env bash\nif [[ \"$*\" == *dense.gguf* ]]; then exit 42; fi\n\
    echo 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\n\
    exec sleep 60\n";

/// A model that died before it was ready under the `fallback` policy: the fallback model is up
/// and says why (`recovery`, `last_crash_log_dir`), with the daemon keeping its logs (`log_dir`)
/// and the prompt cache switched on, so the fallback's restore has an outcome to report
/// (`startup.prompt_cache`).
fn recovered_status() -> Value {
    let dir = TempDir::new("protocol-golden");
    let mut config = config_with_fake_server(&dir, CRASHING_SERVER);
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    config.settings.prompt_cache = true;
    let log_dir = dir.join("logs");
    let recovered = Served::start_logging(config, dir, Some(log_dir));
    recovered
        .supervisor
        .lock_recover()
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Started,
        )
        .unwrap();
    wait_until("the fallback after the crash", PATIENCE, || {
        recovered
            .supervisor
            .lock_recover()
            .recover_exited_model("test");
        !recovered.read("/status")["recovery"].is_null()
    });
    recovered.normalized(recovered.ready_status())
}

/// A model that is still loading, seen by an observer that read a GPU sample (12000 MiB held)
/// and knows the 20000 MiB the previous load of the model peaked at.
fn loading_progress_status() -> Value {
    let loading = Served::with_server(SILENT_SERVER, |_| {});
    loading.supervisor.lock_recover().start_fallback().unwrap();
    loading.status_when("the model to start loading", |status| {
        status["startup"]["state"] == "starting"
    });
    loading
        .supervisor
        .lock_recover()
        .performance
        .model_history()
        .record_peak_vram(20_000);
    let probe = ContextProbeManager::new(loading.dir.join("probes"));
    loading.plane.observe_with_gpu(
        &loading.supervisor,
        &probe,
        Sensors {
            sample_gpu: |_, _| gpu_samples::board(Some(12_000)),
            read_energy_mj: || None,
            fetch_slots: |_, _| Err(HttpError::Connect("no backend behind the fixture".into())),
        },
    );
    let status = loading.status_when("the progress to be published", |status| {
        !status["startup"]["progress"].is_null()
    });
    loading.normalized(status)
}

/// The loaded model of a daemon whose engine gives no request figures at all: `vllm` is the one
/// backend kind that declares a reason (`not_read`), so the status carries `source: null` and a
/// filled `gap` beside the port's zeros. The wire shape of the only real reason, frozen (M7).
/// The launch is the silent fake server, so the model is read while it is coming up: the gap is
/// the running kind's declaration, and the daemon needs no readiness of its own to publish it.
fn vllm_gap_status() -> Value {
    let dir = TempDir::new("protocol-golden");
    let mut config = config_with_fake_server(&dir, SILENT_SERVER);
    let fake_vllm = dir.join("fake-vllm/bin/vllm");
    write_fake_server(&fake_vllm, SILENT_SERVER);
    config
        .backends
        .get_mut("vllm")
        .expect("the fixture catalog has a vllm backend")
        .program = fake_vllm;
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "dense-test")
        .expect("the fixture catalog has dense-test");
    model.backend = "vllm".to_string();
    // The kind is parsed with the row: naming the vllm runtime is not enough, the launch and
    // the status read the row's own `backend_kind`.
    model.backend_kind = crate::backend_kind::BackendKind::Vllm;
    let served = Served::start(config, dir);
    served
        .supervisor
        .lock_recover()
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Started,
        )
        .unwrap();
    let status = served.status_when("the vllm model's declared gap to be published", |status| {
        status["request_telemetry"]["gap"]["code"] == "not_read"
            && status["request_telemetry"]["source"].is_null()
    });
    served.normalized(status)
}

/// The situations of `/status` that have a golden file, by file name.
fn status_situations() -> Vec<(&'static str, Value)> {
    let (lease, lease_resume) = lease_statuses();
    vec![
        ("status-idle", idle_status()),
        ("status-loading", loading_status()),
        ("status-loading-progress", loading_progress_status()),
        ("status-ready", ready_status()),
        ("status-recovered", recovered_status()),
        ("status-failed", failed_status()),
        ("status-lease", lease),
        ("status-lease-resume", lease_resume),
        ("status-approval", approval_status()),
        ("status-vllm-gap", vllm_gap_status()),
    ]
}

/// `/models` of a daemon over `catalog`, with the weights of every model on disk but those of
/// `absent`, and every backend program a script.
fn models_status(catalog: &str, absent: Option<&str>) -> Value {
    let dir = TempDir::new("protocol-golden");
    let mut config = parse_config(catalog).expect("parse the fixture catalog");
    isolate_cache_dirs(&mut config, &dir);
    config.settings.model_dir = dir.join("models");
    for (index, backend) in config.backends.values_mut().enumerate() {
        backend.program = dir.join(format!("bin/backend-{index}"));
        write_fake_server(&backend.program, "#!/bin/sh\nexit 0\n");
    }
    for model in config
        .models
        .iter()
        .filter(|model| Some(model.key.as_str()) != absent)
    {
        let artifact = config.settings.model_dir.join(&model.file);
        fs::create_dir_all(artifact.parent().expect("a file below the model directory")).unwrap();
        fs::write(artifact, "weights").unwrap();
    }
    let served = Served::start(config, dir);
    let models = served.read("/models");
    served.normalized(models)
}

/// `/models` of a daemon that has read the card: the synthetic board of the observer's pass, with
/// 30317 MiB free of its 32607 and 12000 of them held by the model that runs, and weights of one
/// GiB for every model that has an artifact of its own. The rows carry the verdict that board
/// makes: a resident launch stands on the card, a launch that offloads its layers into system
/// memory is judged against the card and the host together, and the engines that keep their
/// weights outside VRAM are not judged at all. The card's figures are the fixture's, so the file
/// is machine-independent like the others.
fn models_fit() -> Value {
    let dir = TempDir::new("protocol-golden");
    let mut config =
        parse_config(include_str!("../../tests/fixtures/catalog.toml")).expect("parse the catalog");
    isolate_cache_dirs(&mut config, &dir);
    config.settings.model_dir = dir.join("models");
    for (index, backend) in config.backends.values_mut().enumerate() {
        backend.program = dir.join(format!("bin/backend-{index}"));
        write_fake_server(&backend.program, "#!/bin/sh\nexit 0\n");
    }
    for model in config
        .models
        .iter()
        .filter(|model| model.model_ref.is_none())
    {
        let artifact = config.settings.model_dir.join(&model.file);
        fs::create_dir_all(artifact.parent().expect("a file below the model directory")).unwrap();
        let weights = fs::File::create(artifact).unwrap();
        weights.set_len(1_024 * MIB).unwrap();
    }
    let served = Served::start(config, dir);
    // The plane's first publish, so that the publish of the read below keeps the board the
    // observer writes instead of replacing it with the pending sample of a plane that has not
    // looked at the card.
    served.read("/models");
    let probe = ContextProbeManager::new(served.dir.join("probes"));
    served.plane.observe_with_gpu(
        &served.supervisor,
        &probe,
        Sensors {
            sample_gpu: |_, _| gpu_samples::board(Some(12_000)),
            read_energy_mj: || None,
            fetch_slots: |_, _| Err(HttpError::Connect("no backend behind the fixture".into())),
        },
    );
    served.normalized(served.read("/models"))
}

fn catalog_models() -> Value {
    models_status(
        include_str!("../../tests/fixtures/catalog.toml"),
        Some("freetoken-test"),
    )
}

fn slots_models() -> Value {
    models_status(
        include_str!("../../tests/fixtures/slots-catalog.toml"),
        Some("llama-unified-test"),
    )
}

fn polystrata_models() -> Value {
    models_status(
        include_str!("../../tests/fixtures/polystrata-catalog.toml"),
        None,
    )
}

/// The model key the two preflight goldens are about, and the MiB the figures are counted in.
const PREFLIGHT_MODEL: &str = "example-gguf";
const MIB: u64 = 1_048_576;

/// The `409` that `POST /switch` answers when the memory preflight refuses a launch whose weights
/// cannot fit the machine, as the route writes it: the words, the code a client branches on, and
/// the figures the words were written from.
fn preflight_blocked_reply() -> Value {
    let memory = MemoryFacts {
        vram_total_mib: Some(32_000),
        vram_free_mib: Some(30_000),
        ram_total_mib: Some(60_000),
        commit_free_mib: None,
        engine_holds_mib: Some(2_000),
    };
    let preflight = Preflight {
        model: PREFLIGHT_MODEL.to_string(),
        verdict: PreflightVerdict::Block {
            weights_mib: 100_000,
            machine_mib: 92_000,
        },
    };
    let refusal = SupervisorError::PreflightBlocked {
        model: PREFLIGHT_MODEL.to_string(),
        weights_mib: 100_000,
        machine_mib: 92_000,
        facts: Box::new(preflight.facts(&memory, 100_000 * MIB)),
    };
    let (status, body) = crate::control_protocol::outcome(Err(refusal.into()));
    assert_eq!(status, 409, "{body}");
    serde_json::from_str(&body).expect("the daemon answers JSON")
}

/// The `200` that `POST /switch` answers when the memory preflight warns and the switch goes
/// ahead: the line the check wrote, and the same finding as the typed object beside it.
fn preflight_warning_reply() -> Value {
    let memory = MemoryFacts {
        vram_total_mib: Some(32_768),
        vram_free_mib: Some(32_000),
        ram_total_mib: Some(65_536),
        commit_free_mib: None,
        engine_holds_mib: None,
    };
    let preflight = Preflight {
        model: PREFLIGHT_MODEL.to_string(),
        verdict: PreflightVerdict::Warn {
            estimate_mib: 45_000,
            free_mib: 32_000,
        },
    };
    let outcome = SwitchOutcome {
        requested_model: PREFLIGHT_MODEL.to_string(),
        active_model: PREFLIGHT_MODEL.to_string(),
        fallback_cause: None,
        preflight: preflight.report(),
        preflight_facts: Some(preflight.facts(&memory, 40_000 * MIB)),
    };
    let (status, body) = crate::control_protocol::outcome(Ok(outcome));
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).expect("the daemon answers JSON")
}

/// The catalogs of `/models` that have a golden file, by file name.
fn models_situations() -> Vec<(&'static str, Value)> {
    vec![
        ("models-catalog", catalog_models()),
        ("models-slots", slots_models()),
        ("models-polystrata", polystrata_models()),
        ("models-fit", models_fit()),
    ]
}

/// The day figures of a port that routed nothing: a daemon whose public port stands with no
/// request behind it. Every count is zero and no name is in the map — the document of a day
/// that has not started (`GET /gateway/usage`, T-09L).
fn gateway_usage_idle() -> Value {
    let served = Served::with_server(READY_SERVER, |_| {});
    served.normalized(served.read("/gateway/usage"))
}

/// The day figures of a port that counted two roles, one bare model name, one routed switch
/// that landed and one switch a rule refused: the document of the day the Roles screen draws.
/// The counts are the port's own notes (the doors of `role_usage_tests`), the publish is the
/// daemon's, and the read is the route's.
fn gateway_usage_day() -> Value {
    let dir = TempDir::new("gateway-usage-day");
    let mut config = config_with_fake_server(&dir, READY_SERVER);
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let gateway = gateway_for(&supervisor);
    supervisor
        .lock_recover()
        .configure_gateway(
            Arc::clone(&gateway),
            &HibernationPolicy::default(),
            dir.join("prefs.json"),
        )
        .expect("the fixture gateway configures");
    gateway.note_request_for_test("worker");
    gateway.note_request_for_test("worker");
    gateway.note_request_for_test("orchestrator");
    gateway.note_request_for_test("vision-test");
    gateway.note_switch_for_test("aster-7b", "borealis-35b", "orchestrator");
    gateway.note_refusal_for_test();
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    let (code, body) = plane.read("/gateway/usage").expect("the route exists");
    assert_eq!(code, 200, "{body}");
    let mut document: Value = serde_json::from_str(&body).expect("the read answers JSON");
    normalize(&mut document, &dir.path().display().to_string());
    document
}

/// The situations of `GET /gateway/usage` that have a golden file, by file name.
fn gateway_usage_situations() -> Vec<(&'static str, Value)> {
    vec![
        ("gateway-usage-idle", gateway_usage_idle()),
        ("gateway-usage-day", gateway_usage_day()),
    ]
}

/// A gateway over `supervisor`, with the port's head open: the fixture of
/// `gateway_read_tests`, for a golden that counts at the port.
fn gateway_for(supervisor: &Arc<Mutex<Supervisor>>) -> Arc<GatewayPorts> {
    let admission = supervisor.lock_recover().sleep.admission();
    let events = supervisor.lock_recover().event_log();
    GatewayPorts::with_auth(supervisor, events, admission, Limits::DEFAULT, Auth::open())
        .expect("the fixture gateway builds")
}

fn golden_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(GOLDEN_DIR).join(format!("{name}.json"))
}

fn golden(name: &str) -> Value {
    let text = fs::read_to_string(golden_path(name))
        .unwrap_or_else(|error| panic!("read the golden {name}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse the golden {name}: {error}"))
}

#[test]
#[ignore = "rewrites tests/fixtures/protocol from the code; run on purpose and read the diff"]
fn regenerate_protocol_goldens() {
    fs::create_dir_all(GOLDEN_DIR).unwrap();
    let switches = [
        ("switch-preflight-blocked", preflight_blocked_reply()),
        ("switch-preflight-warning", preflight_warning_reply()),
    ];
    for (name, document) in status_situations()
        .into_iter()
        .chain(models_situations())
        .chain(gateway_usage_situations())
        .chain(energy_goldens::energy_situations())
        .chain(switches)
    {
        let mut text = serde_json::to_string_pretty(&document).unwrap();
        text.push('\n');
        fs::write(golden_path(name), text).unwrap();
    }
}

#[test]
fn gateway_usage_matches_golden_idle() {
    assert_eq!(gateway_usage_idle(), golden("gateway-usage-idle"));
}

#[test]
fn gateway_usage_matches_golden_day() {
    assert_eq!(gateway_usage_day(), golden("gateway-usage-day"));
}

#[test]
fn the_day_golden_keeps_the_names_the_port_counted() {
    let day = golden("gateway-usage-day");
    assert_eq!(day["requests"]["worker"], json!(2), "{day}");
    assert_eq!(day["requests"]["orchestrator"], json!(1), "{day}");
    assert_eq!(day["requests"]["vision-test"], json!(1), "{day}");
    assert_eq!(day["switches"]["today"], json!(1), "{day}");
    assert_eq!(day["switches"]["refused"], json!(1), "{day}");
    assert_eq!(day["switches"]["last"]["from"], json!("aster-7b"), "{day}");
    assert_eq!(
        day["switches"]["last"]["to"],
        json!("borealis-35b"),
        "{day}"
    );
    assert_eq!(
        day["switches"]["last"]["role"],
        json!("orchestrator"),
        "the role that caused the switch is in the document"
    );
    assert_eq!(
        day["requests_total"]["worker"],
        json!(2),
        "the totals ride beside the day"
    );
    assert_eq!(
        day["switches"]["last"]["at_ms"],
        json!(0),
        "the moment is the daemon's, and the golden keeps its type"
    );
}

#[test]
fn status_matches_golden_idle() {
    assert_eq!(idle_status(), golden("status-idle"));
}

#[test]
fn status_matches_golden_loading() {
    assert_eq!(loading_status(), golden("status-loading"));
}

#[test]
fn status_matches_golden_loading_progress() {
    assert_eq!(loading_progress_status(), golden("status-loading-progress"));
}

#[test]
fn status_matches_golden_ready() {
    assert_eq!(ready_status(), golden("status-ready"));
}

#[test]
fn status_matches_golden_recovered() {
    assert_eq!(recovered_status(), golden("status-recovered"));
}

#[test]
fn status_matches_golden_failed() {
    assert_eq!(failed_status(), golden("status-failed"));
}

#[test]
fn status_matches_golden_lease() {
    let (held, returned) = lease_statuses();
    assert_eq!(held, golden("status-lease"));
    assert_eq!(returned, golden("status-lease-resume"));
}

#[test]
fn status_matches_golden_approval() {
    assert_eq!(approval_status(), golden("status-approval"));
}

#[test]
fn status_matches_golden_vllm_gap() {
    assert_eq!(vllm_gap_status(), golden("status-vllm-gap"));
}

#[test]
fn switch_refusal_matches_golden_preflight_blocked() {
    assert_eq!(
        preflight_blocked_reply(),
        golden("switch-preflight-blocked")
    );
}

#[test]
fn switch_warning_reply_matches_golden_preflight_warning() {
    assert_eq!(
        preflight_warning_reply(),
        golden("switch-preflight-warning")
    );
}

/// BC-30 (M4 Task 24): the reply of a `POST /switch` the memory preflight had something to say
/// about gained the typed `preflight_facts` object — the model key and the MiB figures the
/// sentence was written from — on the success that warned, on the success of the request that
/// overrode a block, and on the `409` that refused, beside the additive
/// `error_code: "preflight_blocked"`. **Additive**: no key that was there changed its type, a
/// figure the host did not report is no key at all, the words are byte for byte what they were,
/// and `preflight_facts` is absent exactly when `preflight` is. The goldens change with it:
/// `switch-preflight-blocked` gained the code and the object, and `switch-preflight-warning` is
/// new. Pinned by this test, `switch_refusal_matches_golden_preflight_blocked`,
/// `switch_warning_reply_matches_golden_preflight_warning`,
/// `the_409_carries_the_code_and_the_numbers`, `override_true_still_starts_it`,
/// `a_fallback_after_a_warning_answers_with_the_line_and_the_figures` (the arm that fell back
/// has the words and the figures of the check that ran) and
/// `the_sentence_is_byte_equal_to_before`.
#[test]
fn the_preflight_goldens_keep_their_sentences_and_add_their_figures() {
    // The words are what a client has always shown; the typed object beside them is the addition.
    let blocked = golden("switch-preflight-blocked");
    assert_eq!(
        blocked["error"]
            .as_str()
            .expect("the refusal names its words"),
        "model example-gguf cannot fit: its weights alone are 100000 MiB and the machine has \
         92000 MiB of VRAM and RAM together; send \"override\": true (ib switch --override) to \
         start it anyway"
    );
    assert_eq!(blocked["error_code"].as_str(), Some(PREFLIGHT_BLOCKED));
    let warned = golden("switch-preflight-warning");
    assert_eq!(
        warned["preflight"]
            .as_str()
            .expect("the reply carries the line"),
        "model example-gguf may not fit: it needs about 45000 MiB of VRAM and 32000 MiB are \
         available to it"
    );
    assert!(
        warned.get("error_code").is_none(),
        "a switch that went ahead is no refusal"
    );
    // The object's figures are the ones the sentence states, on both replies.
    let block =
        PreflightFacts::from_object(&blocked["preflight_facts"]).expect("the block's figures");
    assert_eq!(
        (block.model.as_str(), block.weights_mib, block.estimate_mib),
        ("example-gguf", Some(100_000), None)
    );
    assert_eq!(
        block.machine_mib(),
        Some(92_000),
        "the two totals of the words"
    );
    let warning =
        PreflightFacts::from_object(&warned["preflight_facts"]).expect("the warning's figures");
    assert_eq!(
        (
            warning.model.as_str(),
            warning.weights_mib,
            warning.estimate_mib,
            warning.available_mib
        ),
        ("example-gguf", Some(40_000), Some(45_000), Some(32_000))
    );
}

#[test]
fn models_match_golden_catalog() {
    assert_eq!(catalog_models(), golden("models-catalog"));
}

#[test]
fn models_match_golden_slots() {
    assert_eq!(slots_models(), golden("models-slots"));
}

#[test]
fn models_match_golden_polystrata() {
    assert_eq!(polystrata_models(), golden("models-polystrata"));
}

#[test]
fn models_match_golden_fit() {
    assert_eq!(models_fit(), golden("models-fit"));
}

/// T-09G: every row of a served model list carries the `fit` object the daemon judged: the verdict
/// word and the parts of the estimate where the launch places them; the list carries beside the
/// rows the card the verdicts were drawn from, once. The rows of a daemon that has read no card
/// answer `unknown` with every figure of that card absent, and the daemon writes no word of the
/// closed set it does not know.
#[test]
fn every_model_row_carries_the_fit_the_daemon_judged() {
    for (name, document) in models_situations() {
        for row in document["models"].as_array().expect("the model list") {
            let fit = &row["fit"];
            assert!(fit.is_object(), "{name}: {row}");
            let verdict = fit["verdict"].as_str().expect("a verdict word");
            assert!(
                matches!(
                    verdict,
                    "gpu" | "system_memory" | "does_not_fit" | "unknown"
                ),
                "{name}: {verdict}"
            );
            for key in ["gpu_budget_mib", "gpu_total_mib", "gpu_held_by_model_mib"] {
                assert!(
                    fit.get(key).is_none(),
                    "{name}: `{key}` stands once in the list, not on the row: {fit}"
                );
            }
            assert!(
                fit["split"].is_null() || fit["split"].is_object(),
                "{name}: {fit}"
            );
        }
        let machine = &document["fit_machine"];
        assert!(machine.is_object(), "{name}: the list states its machine");
        for key in ["gpu_budget_mib", "gpu_total_mib", "gpu_held_by_model_mib"] {
            assert!(
                number_or_null(&machine[key]),
                "{name}: `{key}` is a figure or null: {machine}"
            );
        }
    }

    // The rows of the daemon that read the card are judged: the resident launch stands on the
    // card, and so does the llama.cpp row that states no layer count (the engine's fit fills the
    // card first; the launch that offloads its layers into system memory is judged against the
    // card and the host together, in `model_fit_tests`), and an engine whose weights are not on
    // the card is not judged at all.
    let rows = models_fit();
    let by_key = |key: &str| {
        rows["models"]
            .as_array()
            .expect("the model list")
            .iter()
            .find(|row| row["key"] == json!(key))
            .unwrap_or_else(|| panic!("the daemon lists {key}"))
            .clone()
    };
    assert_eq!(by_key("llama-test")["fit"]["verdict"], "gpu");
    assert_eq!(
        by_key("llama-test")["fit"]["split"]["weights_gpu_mib"],
        1_024,
        "the engine's fit puts every layer of a model the card holds on the card"
    );
    assert_eq!(by_key("llama-test")["fit"]["split"]["weights_ram_mib"], 0);
    assert_eq!(
        rows["fit_machine"]["gpu_budget_mib"], 32_607,
        "30317 free, plus the 12000 the model that runs holds, capped at the card"
    );
    assert_eq!(rows["fit_machine"]["gpu_total_mib"], 32_607);
    assert_eq!(rows["fit_machine"]["gpu_held_by_model_mib"], 12_000);
    assert_eq!(by_key("vllm-test")["fit"]["verdict"], "unknown");
    assert!(by_key("vllm-test")["fit"]["split"].is_null());

    // The parts of a resident launch add up to the estimate the row publishes: one arithmetic,
    // judged, never restated.
    let ninfer = by_key("ninfer-test");
    assert_eq!(ninfer["fit"]["verdict"], "gpu");
    let split = &ninfer["fit"]["split"];
    let sum: u64 = [
        "weights_gpu_mib",
        "weights_ram_mib",
        "kv_mib",
        "overhead_mib",
    ]
    .iter()
    .map(|key| split[key].as_u64().unwrap_or(0))
    .sum();
    assert_eq!(
        sum,
        ninfer["vram_estimate_mib"].as_u64().expect("an estimate"),
        "{ninfer}"
    );
}

fn number_or_null(value: &Value) -> bool {
    value.is_u64() || value.is_null()
}

/// Asserts that `value[key]` exists and `is` accepts it.
fn assert_key(value: &Value, key: &str, is: fn(&Value) -> bool, what: &str) {
    let found = value.get(key);
    assert!(found.is_some_and(is), "key `{key}` must be {what}: {value}");
}

#[test]
fn status_has_the_keys_dsh_reads() {
    let ready = ready_status();
    assert_key(&ready, "model", Value::is_string, "a string");
    assert_key(&ready, "preset", Value::is_string, "a string");
    assert_key(&ready, "port", Value::is_u64, "a number");
    assert_key(&ready, "backend", Value::is_string, "a string");
    assert_key(&ready, "pid", Value::is_u64, "a number");
    assert_eq!(ready["startup"]["state"], "ready");
    assert!(ready["lease"]["holders"].as_array().unwrap().is_empty());
    assert_key(&ready["lease"], "resume", Value::is_null, "null");

    let (lent, waiting) = lease_statuses();
    let holder = &lent["lease"]["holders"][0];
    assert_key(holder, "id", Value::is_string, "a string");
    assert_key(holder, "holder", Value::is_string, "a string");
    assert_key(holder, "pid", Value::is_u64, "a number");
    assert_key(&lent["lease"], "resume", Value::is_null, "null");

    assert_key(&waiting["lease"], "resume", Value::is_object, "an object");

    let idle = idle_status();
    assert_key(&idle, "pid", Value::is_null, "null");
    assert_key(&idle, "model", Value::is_null, "null");
    assert_key(&idle, "startup", Value::is_null, "null");
}

/// The keys that are `null` (or absent) until the daemon has something to say, in the situations
/// that make it say it: the idle, ready and failed goldens never show them filled.
#[test]
fn status_fills_the_keys_that_stay_null_until_something_happens() {
    let recovered = recovered_status();
    assert_key(&recovered, "recovery", Value::is_object, "an object");
    assert_key(
        &recovered["recovery"],
        "failed_model",
        Value::is_string,
        "a string",
    );
    assert_key(
        &recovered["recovery"],
        "cause",
        Value::is_string,
        "a string",
    );
    assert_key(
        &recovered["recovery"],
        "action",
        Value::is_string,
        "a string",
    );
    assert_key(&recovered, "log_dir", Value::is_string, "a string");
    assert_key(
        &recovered,
        "last_crash_log_dir",
        Value::is_string,
        "a string",
    );
    assert_key(
        &recovered["startup"],
        "prompt_cache",
        Value::is_object,
        "an object",
    );
    assert_key(
        &recovered["startup"]["prompt_cache"],
        "state",
        Value::is_string,
        "a string",
    );
    assert_key(
        &recovered["startup"]["prompt_cache"],
        "bytes",
        Value::is_u64,
        "a number",
    );

    let loading = loading_progress_status();
    assert_key(
        &loading["startup"],
        "progress",
        Value::is_object,
        "an object",
    );
    assert_key(
        &loading["startup"]["progress"],
        "vram_mib",
        Value::is_u64,
        "a number",
    );
    assert_key(
        &loading["startup"]["progress"],
        "expected_mib",
        Value::is_u64,
        "a number",
    );
}

#[test]
fn normalize_turns_an_unsigned_integer_into_zero_and_keeps_its_type() {
    let mut document = json!({"pid": 4242, "startup": {"elapsed_ms": 17, "duration_ms": 3}});

    normalize(&mut document, "/tmp/unused");

    assert_eq!(
        document,
        json!({"pid": 0, "startup": {"elapsed_ms": 0, "duration_ms": 0}})
    );
    assert!(document["pid"].is_u64());
}

#[test]
#[should_panic(expected = "`elapsed_ms` must be an unsigned integer on the wire, got 1.5")]
fn normalize_refuses_a_float_where_the_daemon_wrote_an_integer() {
    normalize(&mut json!({"startup": {"elapsed_ms": 1.5}}), "/tmp/unused");
}

#[test]
#[should_panic(expected = "`pid` must be an unsigned integer on the wire, got 4242.0")]
fn normalize_refuses_a_whole_float_too() {
    normalize(&mut json!({"pid": 4242.0}), "/tmp/unused");
}

#[test]
#[should_panic(expected = "`pid` must be an unsigned integer on the wire, got -1")]
fn normalize_refuses_a_negative_number() {
    normalize(&mut json!({"pid": -1}), "/tmp/unused");
}

#[test]
fn normalize_drops_the_reads_only_some_hosts_report() {
    let mut document =
        json!({"startup": {"progress": {"vram_mib": 1, "read_bytes": 9, "read_bytes_per_s": 3}}});

    normalize(&mut document, "/tmp/unused");

    assert_eq!(document, json!({"startup": {"progress": {"vram_mib": 1}}}));
}

#[test]
fn models_rows_have_the_keys_dsh_reads() {
    let catalog = catalog_models();
    assert_key(&catalog, "default_model", Value::is_string, "a string");
    let rows = catalog["models"].as_array().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        assert_key(row, "key", Value::is_string, "a string");
        assert_key(row, "alias", Value::is_string, "a string");
        assert_key(row, "display_name", Value::is_string, "a string");
        assert_key(row, "available", Value::is_boolean, "a boolean");
        assert_key(row, "artifact_available", Value::is_boolean, "a boolean");
        assert_key(row, "backend_executable", Value::is_boolean, "a boolean");
        assert_key(row, "capabilities", Value::is_array, "an array");
        assert_key(row, "preferred_roles", Value::is_array, "an array");
        assert_key(row, "routing_status", Value::is_string, "a string");
        assert_key(row, "task_horizons", Value::is_array, "an array");
        assert_key(row, "speed_tier", Value::is_string, "a string");
        assert_key(row, "parallel_slots", number_or_null, "a number or null");
        assert_key(row, "slot_context", number_or_null, "a number or null");
        assert_key(row, "context", Value::is_u64, "a number");
    }
}

/// BC-09: the control socket's model document gained the `roles` table — every `[roles]` name of
/// the catalog, the model it dispatches to and the mode it asks for, `null` when it names a model
/// alone. It is additive: the document's other keys are where they were, the goldens
/// (`models-slots`, `models-catalog`) carry the table, and a reader of a document without it reads
/// an empty one.
#[test]
fn the_roles_appear_in_the_model_document() {
    let slots = slots_models();
    assert_key(&slots, "roles", Value::is_object, "a table");
    assert_eq!(
        slots["roles"],
        json!({
            "pool-coder": {"model": "llama-pool-test", "mode": null},
            "unified-thinker": {"model": "llama-unified-test", "mode": "thinking"}
        }),
        "the table is the catalog's, in name order, with the mode it asks for"
    );

    // A catalog with no role answers the table empty, not absent, and the document is otherwise
    // the one it was: the keys a client already reads are untouched.
    let catalog = catalog_models();
    assert_eq!(catalog["roles"], json!({}), "no role, an empty table");
    assert_key(
        &catalog,
        "default_model",
        Value::is_string,
        "the key that was there",
    );
    assert_key(
        &catalog,
        "history_persistence",
        Value::is_object,
        "the key that was there",
    );
    assert_key(
        &catalog,
        "models",
        Value::is_array,
        "the key that was there",
    );
}

#[test]
fn the_daemon_never_writes_an_unknown_word() {
    for (name, document) in status_situations() {
        let status: StatusDto = serde_json::from_value(document).unwrap();
        assert!(!status.has_unknown_word(), "{name}: {status:?}");
    }
    for (name, document) in models_situations() {
        let models: ModelsDto = serde_json::from_value(document).unwrap();
        assert!(
            models
                .models
                .iter()
                .all(|row| row.availability != Availability::Unknown),
            "{name}"
        );
    }
}

mod energy_goldens;
mod synthetic_host;
mod tui_fixture_contract_tests;
