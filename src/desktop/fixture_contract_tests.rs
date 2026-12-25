//! The desktop front end's fixture scenarios (`desktop/ui/src/api/scenarios/*.json`) read into the
//! daemon's own types and the shell's, and the shell's own words written to a file the front end
//! parses.
//!
//! The front end renders without a daemon from the scenario files, and its vitest suite parses them
//! with the TypeScript schemas. This is the Rust half of that contract: the parts of a scenario that
//! have a type here are read into it and written back, and the bytes must be the same, so a key the
//! daemon renamed, dropped or added fails here, and a key the scenario invented does too. The parts
//! that are only written (`GET /gateway`, a sample of `GET /telemetry/history`) are compared with
//! what the daemon's type writes, and the product snapshot, which has no wire form that is stable to
//! the byte, is read and compared by its keys.
//!
//! The types the desktop core itself puts on the wire — the connection word, the window state, every
//! notice, the preferences, the session language, the catalog state, the gateway read and the
//! channels — are written once into `desktop/ui/src/api/wire/shell.json` by the Rust types,
//! compared here with that file, and
//! parsed by the TypeScript schemas in `wire.test.ts`: a Rust type that changes its words fails here
//! until the file is regenerated (`cargo test --locked regenerate_shell_wire -- --ignored`), and the
//! file then fails the schemas until they agree. The shapes the window reads are the Rust types'.
use super::credentials::{CredentialEntry, CredentialsView, KeyringState};
use super::dashboard::{DashboardView, GatewayInfo, GatewayReply};
use super::energy_price::PricePerKwh;
use super::events::{ConnectionState, DesktopEvent, Notice, WindowState};
use super::prefs::{
    Contrast, Language, ModelsSort, ModelsView, SessionLanguage, Theme, UiMode, UiPrefs, UiSize,
};
use crate::product::{CatalogState, ProductSnapshot};
use crate::protocol::gateway::{GatewayAuthWord, GatewayDto};
use crate::protocol::models::ModelsDto;
use crate::protocol::status::{StatusDto, TransitionDto};
use crate::telemetry_history::HistorySample;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The scenarios the front end lists in `src/api/schemas.ts` (`SCENARIO_NAMES`).
const NAMES: [&str; 16] = [
    "archived",
    "borrower",
    "daemon-gone",
    "empty",
    "failed",
    "lease",
    "loading",
    "many-models",
    "notel",
    "ready",
    "resident",
    "restoring",
    "sleeping",
    "stopped-by-user",
    "strata",
    "windows",
];

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/scenarios")
}

fn read(path: &Path) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

fn scenarios() -> Vec<(String, Value)> {
    NAMES
        .iter()
        .map(|name| {
            (
                (*name).to_string(),
                read(&directory().join(format!("{name}.json"))),
            )
        })
        .collect()
}

/// A part read into `T` and written back.
fn round_trip<T>(scenario: &str, part: &str, value: &Value) -> Value
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let read: T = serde_json::from_value(value.clone())
        .unwrap_or_else(|error| panic!("{scenario}: {part} does not read: {error}"));
    serde_json::to_value(read).unwrap_or_else(|error| panic!("{scenario}: {part}: {error}"))
}

/// The keys of every object in `value`, as `path -> sorted keys`; arrays contribute their first
/// element's keys under `[]` (the scenarios' rows all have the same shape).
fn shape(value: &Value, path: &str, into: &mut Vec<(String, Vec<String>)>) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<String> = map.keys().cloned().collect();
            keys.sort();
            into.push((path.to_string(), keys));
            for (key, child) in map {
                shape(child, &format!("{path}.{key}"), into);
            }
        }
        Value::Array(items) => {
            if let Some(first) = items.first() {
                shape(first, &format!("{path}[]"), into);
            }
        }
        _ => {}
    }
}

fn shapes(value: &Value) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    shape(value, "$", &mut found);
    found.sort();
    found
}

#[test]
fn the_scenario_directory_holds_exactly_the_listed_files() {
    let mut found: Vec<String> = std::fs::read_dir(directory())
        .expect("the scenario directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    let wanted: Vec<String> = NAMES.iter().map(|name| format!("{name}.json")).collect();
    assert_eq!(found, wanted);
}

#[test]
fn every_scenario_deserializes_into_the_real_dtos() {
    for (name, scenario) in scenarios() {
        let Some(dashboard) = scenario.get("dashboard").filter(|value| !value.is_null()) else {
            assert_eq!(
                name, "daemon-gone",
                "only the scenario without a daemon has no dashboard"
            );
            continue;
        };
        for (part, written) in [
            (
                "status",
                round_trip::<StatusDto>(&name, "status", &dashboard["status"]),
            ),
            (
                "models",
                round_trip::<ModelsDto>(&name, "models", &dashboard["models"]),
            ),
            (
                "transition",
                round_trip::<TransitionDto>(&name, "transition", &dashboard["transition"]),
            ),
        ] {
            assert_eq!(
                written, dashboard[part],
                "{name}: {part} is not what the daemon's type writes"
            );
        }
    }
}

#[test]
fn a_dashboard_has_the_keys_the_daemon_serves() {
    let tui = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tui/running.json"));
    let mut served: Vec<&String> = tui.as_object().expect("an object").keys().collect();
    served.sort();
    for (name, scenario) in scenarios() {
        let Some(dashboard) = scenario["dashboard"].as_object() else {
            continue;
        };
        let mut keys: Vec<&String> = dashboard.keys().collect();
        keys.sort();
        assert_eq!(keys, served, "{name}: the dashboard's top-level keys");
    }
}

#[test]
fn the_gateway_read_is_what_the_daemons_type_writes() {
    for (name, scenario) in scenarios() {
        let Some(gateway) = scenario["gateway"].as_object() else {
            assert_eq!(name, "daemon-gone");
            continue;
        };
        let auth = match gateway["auth"].as_str() {
            Some("token") => GatewayAuthWord::Token,
            Some("off") => GatewayAuthWord::Off,
            other => panic!("{name}: auth is {other:?}"),
        };
        let written = crate::protocol::to_value(&GatewayDto {
            listening: gateway["listening"].as_bool().expect("listening"),
            address: gateway["address"].as_str().expect("address").to_string(),
            port: u16::try_from(gateway["port"].as_u64().expect("port")).expect("a port"),
            auth,
            lan_exposed: gateway["lan_exposed"].as_bool().expect("lan_exposed"),
        });
        assert_eq!(written, scenario["gateway"], "{name}");
    }
}

#[test]
fn the_history_samples_have_the_keys_the_daemon_writes() {
    let sample = HistorySample {
        t_ms: 0,
        prompt_tps: None,
        decode_tps: None,
        prompt_s: None,
        decode_s: None,
        gpu_util: None,
        power_w: None,
        energy_mj: None,
        generated: None,
    };
    let wanted = shapes(&crate::protocol::to_value(&sample));
    for (name, scenario) in scenarios() {
        let history = &scenario["telemetry_history"];
        if history.is_null() {
            continue;
        }
        let mut keys: Vec<&String> = history.as_object().expect("an object").keys().collect();
        keys.sort();
        assert_eq!(keys, ["generation", "interval_ms", "samples"], "{name}");
        assert_eq!(history["interval_ms"], json!(5000), "{name}");
        for sample in history["samples"].as_array().expect("samples") {
            assert_eq!(shapes(sample), wanted, "{name}: a sample's keys");
        }
    }
}

#[test]
fn the_product_snapshot_reads_into_the_product_type_with_the_same_keys() {
    for (name, scenario) in scenarios() {
        let product = &scenario["product"];
        let read: ProductSnapshot = serde_json::from_value(product.clone())
            .unwrap_or_else(|error| panic!("{name}: the product snapshot does not read: {error}"));
        let written = serde_json::to_value(&read).expect("a snapshot serializes");
        assert_eq!(
            shapes(&written),
            shapes(product),
            "{name}: the product snapshot's keys"
        );
        let in_catalog = product["catalog"]["models"]
            .as_array()
            .expect("models")
            .len();
        let in_dashboard = scenario["dashboard"]["models"]["models"]
            .as_array()
            .map_or(0, Vec::len);
        if scenario["connection"] == json!("connected") && name != "empty" {
            assert_eq!(
                in_catalog, in_dashboard,
                "{name}: the two lists name the same models"
            );
        }
    }
}

// --- the types the desktop core writes ------------------------------------------------------------

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/shell.json")
}

/// A gateway read as the daemon writes it, through the shell's reader.
fn gateway(document: Value) -> GatewayInfo {
    let reply: GatewayReply = serde_json::from_value(document).expect("a gateway read");
    reply.into()
}

/// Every notice, once. The match lists every variant without a wildcard: a notice added later does
/// not compile until it is in the list below, and so in the file the front end parses.
fn every_notice() -> Vec<Notice> {
    let all = vec![
        Notice::ModelStoppedFromOutside {
            model: "aster-35b-a3b".into(),
        },
        Notice::ModelReloaded {
            model: "aster-35b-a3b".into(),
        },
        Notice::ResumeGaveUp {
            model: "aster-35b-a3b".into(),
        },
        Notice::LoadRefusedByPause {
            client: Some("agent/1.2".into()),
        },
        Notice::DaemonGone { reason: None },
        Notice::DaemonStoppedByUser,
        Notice::PrefsRestored {
            path: PathBuf::from("~/.config/inference-brain/ui.toml"),
        },
        Notice::TokenRegenerated,
        Notice::PollFailed {
            message: "the daemon did not answer".into(),
        },
        Notice::DownloadNotAdded {
            job: "job-7".into(),
            file: "borealis-27b.gguf".into(),
        },
        Notice::DaemonStartFailed {
            message: "the daemon did not answer within 10 s".into(),
        },
        Notice::AppUpdateAvailable {
            version: "0.11.0".into(),
        },
    ];
    for notice in &all {
        match notice {
            Notice::ModelStoppedFromOutside { .. }
            | Notice::ModelReloaded { .. }
            | Notice::ResumeGaveUp { .. }
            | Notice::LoadRefusedByPause { .. }
            | Notice::DaemonGone { .. }
            | Notice::DaemonStoppedByUser
            | Notice::PrefsRestored { .. }
            | Notice::TokenRegenerated
            | Notice::PollFailed { .. }
            | Notice::DownloadNotAdded { .. }
            | Notice::DaemonStartFailed { .. }
            | Notice::AppUpdateAvailable { .. } => {}
        }
    }
    all
}

/// Preferences with every key away from its default.
fn full_prefs() -> UiPrefs {
    UiPrefs {
        language: Language::De,
        theme: Theme::Light,
        contrast: Contrast::High,
        mode: UiMode::Expert,
        models_view: ModelsView::List,
        models_sort: ModelsSort::Newest,
        ui_size: UiSize::Large,
        reduced_motion: true,
        wizard_done: true,
        energy_price: PricePerKwh::new(0.32).ok(),
        energy_currency: "USD".parse().unwrap_or_default(),
    }
}

/// What the Credentials read answers: a store that answered for every name, and one that did not.
fn credentials_view(available: bool) -> CredentialsView {
    let entry = |name: &str, stored: Option<bool>| CredentialEntry {
        name: name.to_owned(),
        stored,
    };
    if available {
        CredentialsView {
            keyring: KeyringState::Available,
            entries: vec![
                entry("huggingface-token", Some(true)),
                entry("voice-key", Some(false)),
            ],
        }
    } else {
        CredentialsView {
            keyring: KeyringState::Unavailable,
            entries: vec![entry("huggingface-token", None)],
        }
    }
}

/// The events the shell forwards whole, each as the channel it goes out on and the bare payload.
fn forwarded(event: &DesktopEvent) -> Value {
    json!({"channel": event.channel(), "payload": event.payload().expect("a payload")})
}

/// What the Rust types write for the front end, in one document.
fn shell_wire() -> Value {
    let token_gateway = json!({
        "listening": true, "address": "127.0.0.1", "port": 18080, "auth": "token",
        "lan_exposed": false
    });
    let open_gateway = json!({
        "listening": true, "address": "0.0.0.0", "port": 18080, "auth": "off",
        "lan_exposed": true
    });
    let other_gateway = json!({
        "listening": false, "address": "", "port": 0, "auth": "a word of a newer build",
        "lan_exposed": false
    });
    let notice = Notice::ModelReloaded {
        model: "aster-35b-a3b".into(),
    };
    json!({
        "channels": DesktopEvent::CHANNELS,
        "connection": [ConnectionState::Connected, ConnectionState::Lost, ConnectionState::Gone],
        "window": [
            WindowState::default(),
            WindowState { visible: true, focused: false },
            WindowState { visible: false, focused: false },
        ],
        "notices": every_notice(),
        "prefs": [UiPrefs::default(), full_prefs()],
        "session_language": [SessionLanguage::En, SessionLanguage::De],
        "credentials": [credentials_view(true), credentials_view(false)],
        "catalog_state": [
            CatalogState::Present,
            CatalogState::Missing {
                path: PathBuf::from("/home/user/typo/inference-brain.models.toml"),
            },
        ],
        "gateway": [gateway(token_gateway), gateway(open_gateway), gateway(other_gateway)],
        "events": [
            forwarded(&DesktopEvent::Connection(ConnectionState::Lost)),
            forwarded(&DesktopEvent::Window(WindowState::default())),
            forwarded(&DesktopEvent::Notice(notice)),
        ],
    })
}

#[test]
fn the_shell_wire_file_is_what_the_rust_types_write() {
    let written = read(&wire_path());
    assert_eq!(
        written,
        shell_wire(),
        "desktop/ui/src/api/wire/shell.json is not what the Rust types write: run \
         `cargo test --locked regenerate_shell_wire -- --ignored`, read the diff, and make the \
         front end's schemas agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/shell.json from the Rust types"]
fn regenerate_shell_wire() {
    let mut text = serde_json::to_string_pretty(&shell_wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn a_notice_is_an_object_with_a_snake_case_kind() {
    let wire = shell_wire();
    let kinds: Vec<&str> = wire["notices"]
        .as_array()
        .expect("notices")
        .iter()
        .map(|notice| notice["kind"].as_str().expect("every notice has a kind"))
        .collect();
    assert_eq!(
        kinds,
        [
            "model_stopped_from_outside",
            "model_reloaded",
            "resume_gave_up",
            "load_refused_by_pause",
            "daemon_gone",
            "daemon_stopped_by_user",
            "prefs_restored",
            "token_regenerated",
            "poll_failed",
            "download_not_added",
            "daemon_start_failed",
            "app_update_available",
        ]
    );
    assert_eq!(
        wire["notices"][1],
        json!({"kind": "model_reloaded", "model": "aster-35b-a3b"})
    );
}

#[test]
fn the_network_flag_of_the_gateway_keeps_the_daemons_key() {
    // a key the window cannot find reads as false: "this machine only" about an open port
    let open = serde_json::to_value(gateway(json!({
        "listening": true, "address": "0.0.0.0", "port": 18080, "auth": "off",
        "lan_exposed": true
    })))
    .expect("a gateway read");
    assert_eq!(open["lan_exposed"], json!(true), "{open}");
    assert!(open.get("lanExposed").is_none(), "{open}");
}

#[test]
fn every_event_goes_out_on_its_own_channel_with_a_bare_payload() {
    let ready = &scenarios()
        .into_iter()
        .find(|(name, _)| name == "ready")
        .expect("the ready scenario")
        .1;
    let dashboard = DashboardView::from_body(&ready["dashboard"].to_string())
        .expect("the dashboard of a scenario");
    let product: ProductSnapshot =
        serde_json::from_value(ready["product"].clone()).expect("the product snapshot");
    let events = [
        DesktopEvent::Dashboard(Arc::new(dashboard)),
        DesktopEvent::Product(Box::new(product.clone())),
        DesktopEvent::ProductJobs(product.jobs),
        DesktopEvent::Connection(ConnectionState::Connected),
        DesktopEvent::Window(WindowState::default()),
        DesktopEvent::Notice(Notice::DaemonGone { reason: None }),
    ];
    let channels: Vec<&str> = events.iter().map(DesktopEvent::channel).collect();
    assert_eq!(channels, DesktopEvent::CHANNELS);
    assert_eq!(
        events[0].payload().expect("payload"),
        ready["dashboard"],
        "the dashboard goes out as the daemon's document"
    );
    assert_eq!(
        shapes(&events[1].payload().expect("payload")),
        shapes(&ready["product"]),
        "the product snapshot goes out with the keys the scenario has"
    );
    assert_eq!(
        shapes(&events[2].payload().expect("payload")),
        shapes(&ready["product"]["jobs"])
    );
    assert_eq!(events[3].payload().expect("payload"), json!("connected"));
    assert_eq!(
        events[4].payload().expect("payload"),
        json!({"visible": true, "focused": true})
    );
    assert_eq!(
        events[5].payload().expect("payload"),
        json!({"kind": "daemon_gone"})
    );
}

#[test]
fn the_connection_and_the_gateway_of_every_scenario_are_what_the_shell_reads_and_writes() {
    for (name, scenario) in scenarios() {
        let state: ConnectionState = serde_json::from_value(scenario["connection"].clone())
            .unwrap_or_else(|error| panic!("{name}: the connection word: {error}"));
        assert_eq!(
            serde_json::to_value(state).expect("a word"),
            scenario["connection"],
            "{name}"
        );
        if scenario["gateway"].is_null() {
            continue;
        }
        let read = gateway(scenario["gateway"].clone());
        assert_eq!(
            serde_json::to_value(read).expect("a gateway read"),
            scenario["gateway"],
            "{name}: the shell writes the gateway as the daemon does"
        );
    }
}

#[test]
fn the_dashboard_of_every_scenario_is_a_view_the_shell_decodes() {
    for (name, scenario) in scenarios() {
        if scenario["dashboard"].is_null() {
            continue;
        }
        let view = DashboardView::from_body(&scenario["dashboard"].to_string())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            view.status().is_some(),
            "{name}: the status of the dashboard decodes into the daemon's type"
        );
        assert_eq!(
            view.models_revision(),
            scenario["dashboard"]["models_revision"].as_u64(),
            "{name}"
        );
        assert_eq!(
            serde_json::to_value(&view).expect("a view"),
            scenario["dashboard"],
            "{name}: the view goes to the window as the document it was read from"
        );
    }
}

#[test]
fn the_dashboard_of_every_scenario_goes_out_without_its_list_as_the_document_less_its_models() {
    for (name, scenario) in scenarios() {
        if scenario["dashboard"].is_null() {
            continue;
        }
        let view = DashboardView::from_body(&scenario["dashboard"].to_string())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let event = DesktopEvent::Dashboard(Arc::new(view));
        let mut expected = scenario["dashboard"].clone();
        expected
            .as_object_mut()
            .unwrap_or_else(|| panic!("{name}: a dashboard is an object"))
            .remove("models");
        assert_eq!(
            *event
                .payload_listing(super::events::Listing::Held)
                .expect("a payload"),
            expected,
            "{name}: what the window's schema reads as `keep the list you hold`"
        );
        assert_eq!(
            event.models_revision(),
            scenario["dashboard"]["models_revision"].as_u64(),
            "{name}: the revision stays in the document, and is how the shell tells the lists apart"
        );
    }
}
