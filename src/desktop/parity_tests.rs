//! The parity sweep of T-05D (M4 Task 30): every item of O-001 asked of the real doors of the
//! shell, against the fake daemon. The window's own wire is the input (the JSON its API layer
//! sends and the documents its schemas read), the core is the real one, and the daemon is the
//! in-process fake of `daemon_fixture_tests`; the documents the fake serves are written by the
//! daemon's own types where those are reachable (`StatusDto`, `ContextProbeStatusDto`,
//! `TelemetryRing`, `EventsDto`), not typed by hand.
//!
//! One test names each item: the context probe of the Expert view (its three requests, and the
//! state it reads), the pre-start hooks and the approval sidecar of Settings (written with
//! `save_settings`, refused by the validator the daemon shares), the energy of the Activity page
//! (the hour of samples), the lease on Home and Activity (the holder in the status, the release),
//! and the diagnostic package and the credentials of Settings.
//!
//! What the daemon cannot answer yet is asserted as what it is: the window has no door for the
//! earlier leases, the gateway counters or the log, so none is faked here; the front end's
//! `parity` tests pin that its Tauri API leaves those slices out. The electricity price and the
//! energy of any period are the daemon's now (its tariff and its ledger), and the window's doors
//! to them are pinned below.

use super::core::DesktopCore;
use super::core_tests::attach;
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, dashboard_with, status_naming_catalog,
};
use super::error::DesktopError;
use super::parity_wire_tests::{
    RUNNING_MODEL, hook_events_document, lent_lease, probe_document, ring_body,
};
use crate::product::{JobSnapshot, JobStatus, ProductAction};
use crate::protocol::requests::{ProbeProfile, ProbeRequest};
use crate::protocol::status::LeaseDto;
use crate::testkit::{PATIENCE, wait_until};
use serde_json::{Value, json, to_value};
use std::path::Path;
use std::sync::Arc;

// --- the fake's documents ------------------------------------------------------------------------

/// The status of a daemon that names `catalog` as the one it runs, as a document to edit.
fn status_of(catalog: &Path) -> Value {
    serde_json::from_str(&status_naming_catalog(catalog)).expect("the status the fake writes")
}

/// The answers of a daemon whose status is `status` and whose dashboard carries `parts` beside it.
fn serving(status: &Value, parts: &[(&str, Value)]) -> Answers {
    let status = status.to_string();
    let mut dashboard: Value = serde_json::from_str(&dashboard_with(&status, "full"))
        .expect("the dashboard the fake writes");
    let object = dashboard.as_object_mut().expect("a dashboard is an object");
    for (name, part) in parts {
        object.insert((*name).to_owned(), part.clone());
    }
    Answers {
        dashboards: vec![dashboard.to_string()],
        status,
        ..Answers::up()
    }
}

/// Waits for a job the core queued to end, and returns it as the window reads it.
fn finish(core: &DesktopCore, id: &str) -> JobSnapshot {
    let ended = |job: &JobSnapshot| !matches!(job.status, JobStatus::Queued | JobStatus::Running);
    wait_until("the job ends", PATIENCE, || {
        core.product_snapshot()
            .jobs
            .iter()
            .any(|job| job.id == id && ended(job))
    });
    core.product_snapshot()
        .jobs
        .into_iter()
        .find(|job| job.id == id)
        .expect("the job the core queued")
}

/// The action as the window's API layer sends it: the JSON of `product_dispatch`.
fn from_window(wire: Value) -> ProductAction {
    serde_json::from_value(wire).expect("the window sends an action the shell can read")
}

/// The body of the request the fake saw first on `route`.
fn body_of(daemon: &FakeDaemon, route: &str) -> String {
    let request = daemon
        .requests()
        .into_iter()
        .find(|request| request.starts_with(route))
        .unwrap_or_else(|| panic!("the daemon saw no {route}"));
    request
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default()
}

/// The newest dashboard the core told the window, once there is one.
fn newest_view(sink: &Arc<RecordingSink>) -> super::dashboard::DashboardView {
    wait_until("the window is told a dashboard", PATIENCE, || {
        !sink.views().is_empty()
    });
    sink.views().pop().expect("a dashboard")
}

// --- 1. the context probe of the Expert view -----------------------------------------------------

#[test]
fn o001_context_probe_the_state_the_daemon_reports_reaches_the_window_unchanged() {
    let harness = Harness::new("parity-probe-state");
    let document = to_value(probe_document()).expect("the probe document");
    let parts = [("context_probe", document.clone())];
    let (core, _fake, sink) = attach(
        &harness,
        serving(&status_of(&harness.catalog_path()), &parts),
    );

    let view = newest_view(&sink);
    assert_eq!(
        view.component("context_probe"),
        Some(document),
        "the card reads the daemon's own document, key for key"
    );
    core.force_quit();
}

/// The three typed actions the Expert view sends, as `api/contextProbe.ts` writes them, with the
/// route each one reaches. The model's preset is part of every request that names a model.
fn probe_requests() -> [(&'static str, Value); 3] {
    let command = |command: Value| json!({"action": "control", "command": command});
    [
        (
            "/context-probe/estimate",
            command(
                json!({"action": "context_probe", "op": "estimate", "model": RUNNING_MODEL, "preset": "fast"}),
            ),
        ),
        (
            "/context-probe/start",
            command(
                json!({"action": "context_probe", "op": "start", "model": RUNNING_MODEL, "preset": "fast", "depth": "quick"}),
            ),
        ),
        (
            "/context-probe/cancel",
            command(json!({"action": "context_probe", "op": "cancel"})),
        ),
    ]
}

#[test]
fn o001_context_probe_its_three_actions_pass_the_door_and_reach_the_daemon() {
    let harness = Harness::new("parity-probe-requests");
    let named = serving(&status_of(&harness.catalog_path()), &[]);
    let (core, fake, _sink) = attach(&harness, named);

    for (route, wire) in probe_requests() {
        let id = core
            .dispatch(from_window(wire))
            .unwrap_or_else(|error| panic!("{route} is refused at the door: {error:?}"));
        let job = finish(&core, &id);
        assert_eq!(job.status, JobStatus::Succeeded, "{route}: {:?}", job.error);
        assert!(
            fake.saw(&format!("POST {route} ")),
            "the daemon saw {route}"
        );
    }
    for route in ["POST /context-probe/estimate", "POST /context-probe/start"] {
        let sent = body_of(&fake, route);
        let request = ProbeRequest::parse(&sent).expect("the daemon reads the body");
        assert_eq!(request.model, RUNNING_MODEL, "{route}");
        assert_eq!(
            request.preset, "fast",
            "{route}: the preset of the window reaches the daemon"
        );
    }
    let sent = body_of(&fake, "POST /context-probe/start");
    let request = ProbeRequest::parse(&sent).expect("the daemon reads the body of a start");
    assert_eq!(request.profile, Some(ProbeProfile::Quick));
    let estimate = ProbeRequest::parse(&body_of(&fake, "POST /context-probe/estimate"))
        .expect("the daemon reads the body of an estimate");
    assert_eq!(estimate.profile, None, "an estimate names no profile");
    core.force_quit();
}

#[test]
fn o001_context_probe_opens_no_raw_request_not_even_its_own_three_paths() {
    let harness = Harness::new("parity-probe-door");
    let (core, fake, _sink) = attach(&harness, Answers::up());
    let raw = |method: &str, path: &str| {
        from_window(
            json!({"action": "control", "command": {"action": "request", "method": method, "path": path, "body": {}}}),
        )
    };
    let shut = [
        ("POST", "/shutdown"),
        ("POST", "/lease/revoke"),
        ("POST", "/hibernation"),
        ("POST", "/context-probe/estimate"),
        ("POST", "/context-probe/start"),
        ("POST", "/context-probe/cancel"),
        ("POST", "/context-probe/apply"),
        ("POST", "/context-probe/start?model=x"),
        ("POST", "/context-probe/start/../../shutdown"),
        ("post", "/context-probe/start"),
        ("GET", "/context-probe/start"),
    ];
    for (method, path) in shut {
        match core.dispatch(raw(method, path)) {
            Err(DesktopError::Refused { action, .. }) => assert_eq!(action, "request"),
            other => panic!("{method} {path} must be refused at the door: {other:?}"),
        }
    }
    assert!(
        !fake.saw("POST /shutdown")
            && !fake.saw("/lease/revoke")
            && !fake.saw("POST /context-probe"),
        "a refused request is not sent"
    );
    core.force_quit();
}

// --- 2. pre-start hooks and the approval sidecar of Settings -------------------------------------

/// A catalog of two llama.cpp rows, so that a hook can skip one and the other can be the sidecar.
/// The window writes into the file the daemon names; the validator is the daemon's own.
fn configured_catalog(harness: &Harness) {
    let row = |key: &str| {
        format!(
            "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\n\
             context = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\n\
             backend_kind = \"llama-cpp\"\nhint = \"test\"\nargs = []\n"
        )
    };
    let text = format!(
        "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\n\
         default_port = 8081\nmodel_dir = \"models\"\nprompt_cache = false\n\n\
         [backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n\
         [presets.balanced]\nargs = []\n\n{}\n{}",
        row("alpha"),
        row("beta")
    );
    harness
        .dir
        .write("inference-brain.models.toml", text.as_bytes());
}

/// A core attached to a daemon that runs the configured catalog of the run.
fn attach_configured(label: &str) -> (Harness, DesktopCore, FakeDaemon, Arc<RecordingSink>) {
    let harness = Harness::new(label);
    configured_catalog(&harness);
    let answers = serving(&status_of(&harness.catalog_path()), &[]);
    let (core, fake, sink) = attach(&harness, answers);
    (harness, core, fake, sink)
}

/// `save_settings` as the Settings screen sends it, followed to its end.
fn save_settings(core: &DesktopCore, settings: &Value) -> JobSnapshot {
    let wire = json!({"action": "save_settings", "settings": settings});
    let id = core
        .dispatch(from_window(wire))
        .expect("a settings write passes the door");
    finish(core, &id)
}

/// One hook as `hookToWire` of `settings/model.ts` writes it.
fn hook_wire(name: &str, url: &str, timeout_ms: u64, skip: &[&str]) -> Value {
    json!({"name": name, "url": url, "timeout_ms": timeout_ms, "skip_models": skip})
}

fn catalog_text(harness: &Harness) -> String {
    std::fs::read_to_string(harness.catalog_path()).expect("the catalog")
}

#[test]
fn o001_hooks_written_by_the_window_are_the_hooks_the_daemon_loads_and_the_window_reads_back() {
    let (harness, core, _fake, _sink) = attach_configured("parity-hooks");
    let hooks = json!([
        hook_wire(
            "voice-assistant",
            "http://127.0.0.1:8765/api/gpu/release",
            5_000,
            &[]
        ),
        hook_wire(
            "image-unload",
            "http://localhost:8188/free",
            15_000,
            &["beta"]
        ),
    ]);
    let job = save_settings(&core, &json!({"pre_start_hooks": hooks}));
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);

    let loaded = crate::config::parse_config(&catalog_text(&harness)).expect("the daemon loads it");
    let names: Vec<&str> = loaded
        .settings
        .pre_start_hooks
        .iter()
        .map(|hook| hook.name.as_str())
        .collect();
    assert_eq!(names, ["voice-assistant", "image-unload"]);
    assert_eq!(loaded.settings.pre_start_hooks[1].timeout_ms, 15_000);
    assert!(
        !loaded.settings.pre_start_hooks[1].applies_to("beta"),
        "the skipped model never triggers it"
    );
    assert_eq!(
        core.product_snapshot().catalog.settings["pre_start_hooks"],
        hooks,
        "the list the Settings table reads is the list that was written"
    );

    let removal = save_settings(&core, &json!({"pre_start_hooks": null}));
    assert_eq!(removal.status, JobStatus::Succeeded, "{:?}", removal.error);
    assert!(
        core.product_snapshot()
            .catalog
            .settings
            .get("pre_start_hooks")
            .is_none()
    );
    core.force_quit();
}

#[test]
fn o001_hooks_the_daemon_would_refuse_are_refused_in_its_words_and_nothing_is_written() {
    let (harness, core, _fake, _sink) = attach_configured("parity-hooks-refused");
    let before = catalog_text(&harness);
    let refused = [
        (
            "https://127.0.0.1:8765/release",
            5_000,
            vec![],
            "pre_start_hooks `lights`",
        ),
        (
            "http://192.168.1.10:8765/free",
            5_000,
            vec![],
            "pre_start_hooks `lights`",
        ),
        ("http://127.0.0.1:8765/free", 600_000, vec![], "timeout_ms"),
        (
            "http://127.0.0.1:8765/free",
            5_000,
            vec!["no-such-model"],
            "unknown model key `no-such-model`",
        ),
    ];
    for (url, timeout, skip, words) in refused {
        let job = save_settings(
            &core,
            &json!({"pre_start_hooks": [hook_wire("lights", url, timeout, &skip)]}),
        );
        assert_eq!(
            job.status,
            JobStatus::Failed,
            "{url} is not a hook the daemon takes"
        );
        let error = job.error.expect("a failed job says why");
        assert!(error.contains(words), "{url}: {error}");
    }
    assert_eq!(
        catalog_text(&harness),
        before,
        "a refused write leaves the catalog as it was"
    );
    core.force_quit();
}

#[test]
fn o001_hooks_the_last_answer_is_read_from_the_events_the_daemon_publishes() {
    let harness = Harness::new("parity-hook-events");
    let document = hook_events_document();
    let answers = serving(
        &status_of(&harness.catalog_path()),
        &[("events", document.clone())],
    );
    let (core, _fake, sink) = attach(&harness, answers);

    let view = newest_view(&sink);
    assert_eq!(
        view.component("events"),
        Some(document),
        "the table reads the daemon's events as they are"
    );
    core.force_quit();
}

#[test]
fn o001_sidecar_its_three_keys_are_written_loaded_and_taken_away() {
    let (harness, core, _fake, _sink) = attach_configured("parity-sidecar");
    let on =
        json!({"approval_model": "beta", "approval_preset": "balanced", "approval_port": 8092});
    let job = save_settings(&core, &on);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let loaded = crate::config::parse_config(&catalog_text(&harness)).expect("the daemon loads it");
    assert_eq!(loaded.settings.approval_model.as_deref(), Some("beta"));
    assert_eq!(
        core.product_snapshot().catalog.settings["approval_port"],
        json!(8092)
    );

    let off = save_settings(&core, &json!({"approval_model": null}));
    assert_eq!(off.status, JobStatus::Succeeded, "{:?}", off.error);
    assert!(
        core.product_snapshot()
            .catalog
            .settings
            .get("approval_model")
            .is_none()
    );

    let before = catalog_text(&harness);
    let ghost = save_settings(&core, &json!({"approval_model": "ghost"}));
    assert_eq!(
        ghost.status,
        JobStatus::Failed,
        "a sidecar that is not a model of the catalog"
    );
    assert!(ghost.error.expect("words").contains("ghost"));
    assert_eq!(catalog_text(&harness), before);
    core.force_quit();
}

// --- 3. energy and cost of the Activity page -----------------------------------------------------

#[test]
fn o001_energy_the_hours_power_and_counter_reach_the_window_as_the_card_reported_them() {
    let harness = Harness::new("parity-energy");
    let fake_answers = Answers {
        history: ring_body(Some(312)),
        ..Answers::up()
    };
    let (core, _fake, _sink) = attach(&harness, fake_answers);

    let history = core.telemetry_history().expect("the hour of samples");
    let samples = history["samples"].as_array().expect("samples");
    assert_eq!(samples.len(), 12);
    assert_eq!(samples[11]["power_w"], json!(312.0));
    let first = samples[0]["energy_mj"].as_u64().expect("the counter");
    let last = samples[11]["energy_mj"].as_u64().expect("the counter");
    assert_eq!(
        last - first,
        11 * 5_000 * 312,
        "the window works the energy out of the counter's difference"
    );
    core.force_quit();
}

#[test]
fn o001_energy_a_board_without_power_stays_unknown_and_is_never_a_zero() {
    let harness = Harness::new("parity-energy-unknown");
    let fake_answers = Answers {
        history: ring_body(None),
        ..Answers::up()
    };
    let (core, _fake, _sink) = attach(&harness, fake_answers);

    let history = core.telemetry_history().expect("the hour of samples");
    for sample in history["samples"].as_array().expect("samples") {
        assert_eq!(sample["power_w"], Value::Null, "{sample}");
        assert_eq!(sample["energy_mj"], Value::Null, "{sample}");
    }
    core.force_quit();
}

#[test]
fn o001_energy_the_electricity_price_has_no_catalog_key_it_is_the_daemons_tariff() {
    let (harness, core, _fake, _sink) = attach_configured("parity-price");
    let before = catalog_text(&harness);
    let job = save_settings(&core, &json!({"electricity_price_per_kwh": 0.32}));
    assert_eq!(
        job.status,
        JobStatus::Failed,
        "the catalog has no price: the tariff is the daemon's state (`POST /energy/tariff`)"
    );
    assert!(
        job.error
            .expect("words")
            .contains("unknown field `electricity_price_per_kwh`")
    );
    assert_eq!(catalog_text(&harness), before);
    core.force_quit();
}

#[test]
fn o001_energy_the_windows_figures_are_the_daemons_ledger() {
    let golden = include_str!("../../tests/fixtures/protocol/energy-history-day.json");
    let harness = Harness::new("parity-energy-ledger");
    let answers = Answers {
        energy_history: golden.to_owned(),
        shutdown_closes: true,
        ..Answers::up()
    };
    let (core, fake, _sink) = attach(&harness, answers);

    let history = core
        .energy_history(&super::energy::EnergyQuery {
            from_ms: 1_793_491_200_000,
            to_ms: 1_793_512_800_000,
            step: super::energy::EnergyStep::Hour,
        })
        .expect("the ledger answers");

    let wanted: Value = serde_json::from_str(golden).expect("the golden");
    assert_eq!(
        to_value(&history).expect("serializes"),
        wanted,
        "the window works nothing out: it shows the ledger's document"
    );
    assert!(fake.saw("GET /energy/history?from_ms=1793491200000"));
    core.force_quit();
}

#[test]
fn o001_energy_a_price_set_in_the_window_is_the_daemons_tariff() {
    let (_harness, core, fake, _sink) = attach_configured("parity-energy-tariff");
    let set = json!({
        "action": "control",
        "command": {"action": "set_tariff", "per_kwh": 0.32, "currency": "EUR",
                    "applies": "from_now", "if_absent": false}
    });
    let id = core.dispatch(from_window(set)).expect("the door is open");

    let job = finish(&core, &id);

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let body: Value =
        serde_json::from_str(&body_of(&fake, "POST /energy/tariff")).expect("a JSON body");
    assert_eq!(
        body,
        json!({"per_kwh": 0.32, "currency": "EUR", "applies": "from_now", "if_absent": false})
    );
    let clear = json!({"action": "control", "command": {"action": "clear_tariff"}});
    let id = core.dispatch(from_window(clear)).expect("the door is open");
    assert_eq!(finish(&core, &id).status, JobStatus::Succeeded);
    assert!(
        fake.requests()
            .iter()
            .any(|request| request.starts_with("POST /energy/tariff")
                && request.ends_with(r#"{"clear":true}"#))
    );
    core.force_quit();
}

#[test]
fn t09h_load_last_model_written_by_the_window_is_the_setting_the_daemon_loads() {
    let (harness, core, _fake, _sink) = attach_configured("parity-load-last");
    let before = crate::config::parse_config(&catalog_text(&harness)).expect("the daemon loads it");
    assert!(!before.settings.load_last_model, "off by default");

    let job = save_settings(&core, &json!({"load_last_model": true}));

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let loaded = crate::config::parse_config(&catalog_text(&harness)).expect("the daemon loads it");
    assert!(loaded.settings.load_last_model);
    assert_eq!(
        core.product_snapshot().catalog.settings["load_last_model"],
        json!(true),
        "the table Settings reads is the one that was written"
    );
    let off = save_settings(&core, &json!({"load_last_model": null}));
    assert_eq!(off.status, JobStatus::Succeeded, "{:?}", off.error);
    let again = crate::config::parse_config(&catalog_text(&harness)).expect("the daemon loads it");
    assert!(!again.settings.load_last_model, "a null takes the key out");
    core.force_quit();
}

#[test]
fn t09h_default_port_is_a_catalog_setting_the_daemon_validates() {
    let (harness, core, _fake, _sink) = attach_configured("parity-default-port");

    let wrong = save_settings(&core, &json!({"default_port": 70_000}));
    assert_eq!(wrong.status, JobStatus::Failed, "a port is at most 65535");
    let right = save_settings(&core, &json!({"default_port": 9100}));

    assert_eq!(right.status, JobStatus::Succeeded, "{:?}", right.error);
    let loaded = crate::config::parse_config(&catalog_text(&harness)).expect("the daemon loads it");
    assert_eq!(loaded.settings.default_port.get(), 9100);
    core.force_quit();
}

// --- 4. the lease on Home and Activity -----------------------------------------------------------

fn lent_status(catalog: &Path) -> Value {
    let mut status = status_of(catalog);
    status["lease"] = to_value(lent_lease()).expect("a lease document");
    status
}

#[test]
fn o001_lease_the_holder_in_the_status_reaches_the_window_and_the_release_ends_it() {
    let harness = Harness::new("parity-lease");
    let lent = lent_status(&harness.catalog_path());
    let (core, fake, sink) = attach(&harness, serving(&lent, &[]));

    let view = newest_view(&sink);
    let status = view.component("status").expect("the status");
    assert_eq!(status["lease"]["holders"][0]["holder"], "render-job");
    assert_eq!(status["lease"]["holders"][0]["pid"], 4_242);
    assert_eq!(status["lease"]["resume"]["model"], RUNNING_MODEL);

    core.revoke_lease()
        .expect("the take back reaches the daemon");
    assert!(
        fake.saw("POST /lease/revoke HTTP/1.1"),
        "the daemon saw the take back"
    );

    fake.set_answers(serving(&status_of(&harness.catalog_path()), &[]));
    core.poll_now();
    let sink = Arc::clone(&sink);
    wait_until("the window is told the card is free", PATIENCE, move || {
        sink.views()
            .last()
            .and_then(|view| view.component("status"))
            .is_some_and(|status| {
                status["lease"]["holders"]
                    .as_array()
                    .is_none_or(Vec::is_empty)
            })
    });
    core.force_quit();
}

#[test]
fn o001_lease_a_daemon_that_does_not_answer_the_release_is_a_refusal_in_words() {
    let harness = Harness::new("parity-lease-gone");
    let (core, fake, _sink) = attach(
        &harness,
        serving(&lent_status(&harness.catalog_path()), &[]),
    );
    fake.go_offline();

    match core.revoke_lease() {
        Err(DesktopError::Control { path, .. }) => assert_eq!(path, "/lease/revoke"),
        other => panic!("a take back nobody answers is a refusal with its route: {other:?}"),
    }
    core.force_quit();
}

#[test]
fn o001_lease_history_is_not_a_document_of_the_daemon_so_the_window_says_it_cannot_tell() {
    // The daemon lists a lease while it lasts: `holders` and the model that resumes. The Activity
    // list of earlier leases is a fixture-only slice until a key like this one exists.
    let keys: Vec<String> = to_value(LeaseDto::default())
        .expect("a lease document")
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        keys,
        ["holders", "resume"],
        "a history key is the follow-up this test waits for"
    );
}

// --- 5. the diagnostic package and the credentials of Settings -----------------------------------

const CANARY: &str = "ib_test_parity_canary_value_0001";

/// What the person ticked beside the folder: the control call history and the logs, both off by default.
#[derive(Clone, Copy, Default)]
struct Ticked {
    history: bool,
    logs: bool,
}

fn export_wire(destination: &Path, ticked: Ticked) -> Value {
    json!({
        "action": "export_diagnostics",
        "destination": destination,
        "include_request_history": ticked.history,
        "include_logs": ticked.logs,
    })
}

fn entries_of(path: &Path) -> Vec<(String, String)> {
    let file = std::fs::File::open(path).expect("the package");
    let mut archive = zip::ZipArchive::new(file).expect("a zip archive");
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).expect("an entry");
            let mut text = String::new();
            std::io::Read::read_to_string(&mut entry, &mut text).expect("text entries");
            (entry.name().expect("a named entry").into_owned(), text)
        })
        .collect()
}

fn names_of(entries: &[(String, String)]) -> Vec<&str> {
    entries.iter().map(|(name, _)| name.as_str()).collect()
}

#[test]
fn o001_diagnostics_the_default_package_is_typed_private_and_created_once() {
    use std::os::unix::fs::PermissionsExt;
    let harness = Harness::new("parity-diagnostics");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    harness.dir.write("export/.keep", b"");
    let target = harness
        .dir
        .join("export/inference-brain-diagnostics-20261031-141530.zip");

    let id = core
        .dispatch(from_window(export_wire(&target, Ticked::default())))
        .expect("the door is open");
    let job = finish(&core, &id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert!(
        job.message.contains("best-effort"),
        "the notice travels with the job: {}",
        job.message
    );
    let mode = std::fs::metadata(&target)
        .expect("the package")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "a package starts private");
    let entries = entries_of(&target);
    let names = names_of(&entries);
    for part in ["manifest.json", "metadata.json", "status.json"] {
        assert!(names.contains(&part), "{part} in {names:?}");
    }
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("logs/") || *name == "request-history.json")
    );

    let again = core
        .dispatch(from_window(export_wire(&target, Ticked::default())))
        .expect("queued");
    let second = finish(&core, &again);
    assert_eq!(
        second.status,
        JobStatus::Failed,
        "an existing package is never overwritten"
    );
    assert!(second.error.is_some_and(|words| !words.is_empty()));
    core.force_quit();
}

#[test]
fn o001_diagnostics_logs_and_history_are_added_only_when_asked_and_a_secret_in_a_log_is_scrubbed() {
    let harness = Harness::new("parity-diagnostics-asked");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    let logs = core.product_snapshot().paths.logs;
    std::fs::create_dir_all(&logs).expect("the product's log directory");
    std::fs::write(
        logs.join("daemon.log"),
        format!("started\nAuthorization: Bearer {CANARY}\n"),
    )
    .expect("a log");
    harness.dir.write("export/.keep", b"");
    let target = harness.dir.join("export/with-everything.zip");

    let id = core
        .dispatch(from_window(export_wire(
            &target,
            Ticked {
                history: true,
                logs: true,
            },
        )))
        .expect("the door is open");
    let job = finish(&core, &id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let entries = entries_of(&target);
    let names = names_of(&entries);
    assert!(names.contains(&"request-history.json"), "{names:?}");
    assert!(names.contains(&"logs/daemon.log"), "{names:?}");
    assert!(
        entries.iter().all(|(_, text)| !text.contains(CANARY)),
        "the bearer value is not in the package"
    );
    core.force_quit();
}

#[test]
fn o001_diagnostics_a_destination_that_is_not_a_package_in_a_folder_is_refused_in_words() {
    let harness = Harness::new("parity-diagnostics-refused");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    harness.dir.write("export/.keep", b"");
    for destination in [
        harness.dir.join("export/notes.txt"),
        harness.dir.join("no-such-folder/package.zip"),
    ] {
        let id = core
            .dispatch(from_window(export_wire(&destination, Ticked::default())))
            .expect("queued");
        let job = finish(&core, &id);
        assert_eq!(job.status, JobStatus::Failed, "{}", destination.display());
        assert!(job.error.is_some_and(|words| !words.is_empty()));
        assert!(!destination.exists(), "a refused export writes nothing");
    }
    core.force_quit();
}

fn credential_wire(action: &str, name: &str, value: Option<&str>) -> Value {
    match value {
        Some(value) => json!({"action": action, "name": name, "value": value}),
        None => json!({"action": action, "name": name}),
    }
}

#[test]
fn o001_credentials_a_name_the_keyring_refuses_fails_in_words_and_the_value_goes_nowhere() {
    let harness = Harness::new("parity-credentials");
    let (core, _fake, sink) = attach(&harness, Answers::up());
    let store = credential_wire("store_credential", "bad name", Some(CANARY));
    let id = core
        .dispatch(from_window(store))
        .expect("the door is open for another name");
    let job = finish(&core, &id);
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(
        job.error.as_deref(),
        Some("credential name must use only ASCII letters, digits, '.', '_' or '-'")
    );
    let empty = credential_wire("store_credential", "acme-registry", Some(""));
    let id = core.dispatch(from_window(empty)).expect("queued");
    assert_eq!(
        finish(&core, &id).error.as_deref(),
        Some("credential value cannot be empty")
    );
    let remove = credential_wire("remove_credential", "bad name", None);
    let id = core.dispatch(from_window(remove)).expect("queued");
    assert_eq!(finish(&core, &id).status, JobStatus::Failed);

    let snapshot = serde_json::to_string(&core.product_snapshot()).expect("a snapshot");
    assert!(
        !snapshot.contains(CANARY),
        "the value is in no job, error or message"
    );
    let told: String = sink
        .products()
        .iter()
        .filter_map(|product| serde_json::to_string(product).ok())
        .collect();
    assert!(
        !told.contains(CANARY),
        "the value is in no event the window is sent"
    );
    for job in core.product_snapshot().jobs {
        let log = std::fs::read_to_string(&job.log_path).unwrap_or_default();
        assert!(!log.contains(CANARY), "{}", job.log_path.display());
    }
    core.force_quit();
}

#[test]
fn o001_credentials_the_gateway_key_has_its_own_door_and_the_credential_store_refuses_it() {
    let harness = Harness::new("parity-credentials-token");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    for (action, value) in [
        ("store_credential", Some(CANARY)),
        ("remove_credential", None),
    ] {
        let wire = credential_wire(action, "gateway-token", value);
        match core.dispatch(from_window(wire)) {
            Err(DesktopError::Refused {
                action: refused,
                reason,
            }) => {
                assert_eq!(refused, action);
                assert!(reason.contains("own door"), "{reason}");
            }
            other => panic!("{action} on the gateway key must be refused: {other:?}"),
        }
    }
    core.force_quit();
}
