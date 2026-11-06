//! The status and models types: the words on the wire, what a client does with a word it does
//! not know, and that the golden files read into the types and back to the same bytes.
use super::models::{Availability, FitVerdict, ModelRowDto, ModelsDto};
use super::role_usage::RoleUsageDto;
use super::status::{
    ApprovalState, HibernationState, ProcessState, RecoveryAction, RecoveryCause, StartupState,
    StatusDto, TransitionPhase, TransitionState,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::fmt::{Debug, Display};
use std::path::Path;

const STATUS_GOLDENS: [&str; 7] = [
    "status-idle",
    "status-loading",
    "status-ready",
    "status-failed",
    "status-lease",
    "status-lease-resume",
    "status-approval",
];
const MODELS_GOLDENS: [&str; 4] = [
    "models-catalog",
    "models-slots",
    "models-polystrata",
    "models-fit",
];
/// The day figures of the public port, the body of `GET /gateway/usage` (T-09L).
const GATEWAY_USAGE_GOLDENS: [&str; 2] = ["gateway-usage-idle", "gateway-usage-day"];

fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/protocol")
        .join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

/// Each of `known` is written as its `Display` word and read back from it, and a word from a
/// newer daemon reads as `Unknown`, which is also what a missing key reads as.
fn assert_words<T>(known: &[T], words: &[&str])
where
    T: Copy + Debug + Default + Display + PartialEq + Serialize + DeserializeOwned,
{
    let shown: Vec<String> = known.iter().map(ToString::to_string).collect();
    assert_eq!(shown, words);
    for (value, word) in known.iter().zip(words) {
        assert_eq!(serde_json::to_value(value).unwrap(), json!(word));
        assert_eq!(serde_json::from_value::<T>(json!(word)).unwrap(), *value);
        assert_ne!(*value, T::default(), "{word} is not the unknown default");
    }
    let future: T = serde_json::from_value(json!("a word from a newer daemon")).unwrap();
    assert_eq!(future, T::default());
    assert_eq!(future.to_string(), "unknown");
    // Written back, a word this build does not know is `unknown` like `Display` says, not the
    // variant's name: a client that passes a status on does not pass on a capitalized word.
    assert_eq!(serde_json::to_value(future).unwrap(), json!("unknown"));
}

#[test]
fn startup_state_strings_round_trip() {
    assert_words(
        StartupState::KNOWN,
        &[
            "starting",
            "main_loop",
            "restoring_cache",
            "ready",
            "failed",
            "unavailable",
            "cancelled",
        ],
    );
}

#[test]
fn startup_states_that_load_are_the_ones_before_ready() {
    for state in StartupState::KNOWN {
        let loading = matches!(
            state,
            StartupState::Starting | StartupState::MainLoop | StartupState::RestoringCache
        );
        assert_eq!(state.is_loading(), loading, "{state}");
        assert_eq!(state.is_ready(), *state == StartupState::Ready, "{state}");
    }
    assert!(!StartupState::Unknown.is_loading() && !StartupState::Unknown.is_ready());
}

#[test]
fn transition_phases_are_the_ones_the_daemon_publishes() {
    assert_words(
        TransitionPhase::KNOWN,
        &[
            "idle",
            "spawning",
            "loading",
            "restoring_cache",
            "ready",
            "failed",
            "stopping",
            "saving_cache",
            "releasing_gpu",
        ],
    );
    // The phases of a start or stop in progress: the tray, the cockpit and the control plane
    // all ask `is_moving`, there is no second list.
    let moving: Vec<_> = TransitionPhase::KNOWN
        .iter()
        .filter(|phase| phase.is_moving())
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        moving,
        [
            "spawning",
            "loading",
            "restoring_cache",
            "stopping",
            "saving_cache",
            "releasing_gpu",
        ]
    );
    assert!(!TransitionPhase::Unknown.is_moving());
}

#[test]
fn every_other_enum_keeps_its_words() {
    assert_words(ProcessState::KNOWN, &["running", "stopped", "crashed"]);
    assert_words(TransitionState::KNOWN, &["idle", "running"]);
    assert_words(ApprovalState::KNOWN, &["disabled", "running", "stopped"]);
    assert_words(
        HibernationState::KNOWN,
        &[
            "stopped",
            "waking",
            "disabled",
            "loaded",
            "saving",
            "sleeping",
            "leased",
            "unavailable",
            "shutdown",
        ],
    );
    assert_words(RecoveryAction::KNOWN, &["stayed_stopped", "fallback"]);
    assert_words(RecoveryCause::KNOWN, &["start_failure", "unexpected_exit"]);
    // AR1 adds the fifth word: the row is an archived card, listed by `/models` and never routed.
    assert_words(
        Availability::KNOWN,
        &[
            "available",
            "remote",
            "missing",
            "backend-missing",
            "archived",
        ],
    );
    // T-09G: the verdict a row's `fit` carries. The fourth word of the closed set is the macro's
    // own `unknown`, which our daemon writes for a row it has too little to judge and never as a
    // variant of its own.
    assert_words(FitVerdict::KNOWN, &["gpu", "system_memory", "does_not_fit"]);
}

#[test]
fn a_status_from_a_newer_daemon_still_reads() {
    let mut document = golden("status-ready");
    document["state"] = json!("hibernating");
    document["startup"]["state"] = json!("warming_up");
    document["transition"]["phase"] = json!("draining");
    document["startup"]["new_key"] = json!({"nested": true});
    document["new_top_level_key"] = json!([1, 2]);

    let status: StatusDto = serde_json::from_value(document).unwrap();

    assert_eq!(status.state, ProcessState::Unknown);
    assert_eq!(status.startup_state(), Some(StartupState::Unknown));
    assert_eq!(
        status
            .transition
            .as_ref()
            .map(|transition| transition.phase),
        Some(TransitionPhase::Unknown)
    );
    assert_eq!(status.model.as_deref(), Some("vision-test"));
    assert!(status.has_unknown_word());
}

/// The status of a daemon always carries `backend_port`, `null` when the model publishes no port
/// of its own; the native port is that key, never the public one.
#[test]
fn native_port_is_the_backend_port_key_and_never_the_public_one() {
    let both: StatusDto =
        serde_json::from_value(json!({"port": 8080, "backend_port": 19_001})).unwrap();
    assert_eq!(both.native_port(), Some(19_001), "the backend's own port");
    assert_eq!(
        both.port,
        Some(8080),
        "the public port stays the public one"
    );

    let published: StatusDto =
        serde_json::from_value(json!({"port": 8080, "backend_port": null})).unwrap();
    assert_eq!(
        published.native_port(),
        None,
        "a published status with no backend port has none"
    );

    // A document that leaves the key out is the same question: the old reader of the document
    // asked for `backend_port` and found it, so it never fell through to `port`.
    let without: StatusDto = serde_json::from_value(json!({"port": 8080})).unwrap();
    assert_eq!(without.native_port(), None);
}

#[test]
fn a_key_that_is_missing_reads_as_its_default() {
    let status: StatusDto = serde_json::from_value(json!({})).unwrap();
    assert_eq!(status, StatusDto::default());
    assert_eq!(status.startup_state(), None);

    let partial: StatusDto =
        serde_json::from_value(json!({"model": "qwen", "startup": {"state": "ready"}})).unwrap();
    assert_eq!(partial.model.as_deref(), Some("qwen"));
    assert_eq!(partial.startup_state(), Some(StartupState::Ready));
    assert!(partial.lease.holders.is_empty());
}

/// T-09G: the `fit` object of a model row. A row written by a build that judges nothing carries no
/// such key and reads as `None`, which is what tells a client to judge the row from
/// `vram_estimate_mib` and the capacity it reads itself; a served row's object reads whole, a
/// figure the host did not report is `null` and never a zero, and the parts of the split stay a
/// document of their own. The card the verdicts were judged against stands once in the list, not
/// on the row.
#[test]
fn a_models_row_reads_the_fit_the_daemon_gives_it() {
    let unjudged: ModelRowDto = serde_json::from_value(json!({"key": "m"})).unwrap();
    assert!(
        unjudged.fit.is_none(),
        "a row of an older daemon judges nothing"
    );
    let nulled: ModelRowDto = serde_json::from_value(json!({"key": "m", "fit": null})).unwrap();
    assert!(
        nulled.fit.is_none(),
        "a `null` where the object stands is the absence"
    );

    let served: ModelRowDto = serde_json::from_value(json!({
        "key": "m",
        "fit": {
            "verdict": "system_memory",
            "split": {
                "weights_gpu_mib": null,
                "weights_ram_mib": 66_560,
                "kv_mib": 4_096,
                "overhead_mib": 2_048
            }
        }
    }))
    .unwrap();
    let fit = served.fit.expect("the served row states a verdict");
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    let split = fit.split.expect("the offload states its parts");
    assert_eq!(
        split.weights_gpu_mib, None,
        "the card's share of an offloading launch is no figure the daemon has"
    );
    assert_eq!(split.weights_ram_mib, Some(66_560));
    assert_eq!(split.kv_mib, Some(4_096));

    // The machine of the list: a figure the host did not report is `null`, and a list of an older
    // daemon, or the supervisor's cached one, states none.
    let list: ModelsDto = serde_json::from_value(json!({
        "models": [],
        "fit_machine": {
            "gpu_budget_mib": 30_317,
            "gpu_total_mib": 32_607,
            "gpu_held_by_model_mib": null
        }
    }))
    .unwrap();
    let machine = list.fit_machine.expect("the list states its machine");
    assert_eq!(machine.gpu_budget_mib, Some(30_317));
    assert_eq!(machine.gpu_total_mib, Some(32_607));
    assert_eq!(
        machine.gpu_held_by_model_mib, None,
        "no holding reported, and no zero"
    );
    let older: ModelsDto = serde_json::from_value(json!({"models": []})).unwrap();
    assert!(older.fit_machine.is_none());
    let nulled: ModelsDto =
        serde_json::from_value(json!({"models": [], "fit_machine": null})).unwrap();
    assert!(nulled.fit_machine.is_none());

    // A verdict word from a newer daemon reads as unknown, the way every closed set of this
    // document does, and so does a missing one.
    let future: ModelRowDto =
        serde_json::from_value(json!({"key": "m", "fit": {"verdict": "cluster"}})).unwrap();
    assert_eq!(future.fit.expect("the object").verdict, FitVerdict::Unknown);
    let bare: ModelRowDto = serde_json::from_value(json!({"key": "m", "fit": {}})).unwrap();
    assert_eq!(bare.fit.expect("the object").verdict, FitVerdict::Unknown);
    assert!(bare.fit.expect("the object").split.is_none());
}

#[test]
fn every_status_golden_reads_into_the_type_and_writes_the_same_bytes() {
    for name in STATUS_GOLDENS {
        let document = golden(name);
        let status: StatusDto = serde_json::from_value(document.clone()).unwrap();
        assert!(!status.has_unknown_word(), "{name}");
        assert_eq!(super::to_value(&status), document, "{name}");
    }
}

#[test]
fn every_models_golden_reads_into_the_type_and_writes_the_same_bytes() {
    for name in MODELS_GOLDENS {
        let document = golden(name);
        let models: ModelsDto = serde_json::from_value(document.clone()).unwrap();
        assert!(!models.models.is_empty(), "{name}");
        assert!(
            models
                .models
                .iter()
                .all(|row| row.availability != Availability::Unknown),
            "{name}"
        );
        assert_eq!(super::to_value(&models), document, "{name}");
    }
}

/// The day figures read into the daemon's type and write the same bytes, so the keys of
/// `gateway-usage-*.json` are exactly the keys of `protocol::role_usage` — and those are the keys
/// the window's schema of the same name reads (`desktop/ui/src/api/roleUsage.ts`, T-09L).
#[test]
fn every_gateway_usage_golden_reads_into_the_type_and_writes_the_same_bytes() {
    for name in GATEWAY_USAGE_GOLDENS {
        let document = golden(name);
        let usage: RoleUsageDto = serde_json::from_value(document.clone()).expect(name);
        assert_eq!(super::to_value(&usage), document, "{name}");
    }
}

#[test]
fn the_day_golden_keeps_the_names_the_port_counted() {
    let usage: RoleUsageDto =
        serde_json::from_value(golden("gateway-usage-day")).expect("the day golden reads");
    assert_eq!(usage.requests.get("worker").copied(), Some(2), "{usage:?}");
    assert_eq!(usage.requests.get("vision-test").copied(), Some(1));
    assert_eq!(usage.switches.today, 1);
    assert_eq!(usage.switches.refused, 1);
    let last = usage.switches.last.expect("the day has a landed switch");
    assert_eq!(
        (last.from.as_deref(), last.to.as_str()),
        (Some("aster-7b"), "borealis-35b")
    );
    assert_eq!(
        last.role.as_deref(),
        Some("orchestrator"),
        "the role is named"
    );
    assert!(usage.requests.contains_key("orchestrator"));
    assert_eq!(
        usage.requests_total, usage.requests,
        "the golden's day is the whole run, and the totals say so"
    );
}

#[test]
fn the_progress_of_a_loading_model_is_written_only_for_the_fields_known() {
    let mut document = golden("status-loading");
    document["startup"]["progress"] = json!({"vram_mib": 0, "read_bytes": 12});

    let status: StatusDto = serde_json::from_value(document.clone()).unwrap();

    let progress = status.startup.as_ref().unwrap().progress.as_ref().unwrap();
    assert_eq!(
        (progress.vram_mib, progress.read_bytes),
        (Some(0), Some(12))
    );
    assert_eq!(super::to_value(&status), document);
}

#[test]
fn a_word_from_a_newer_daemon_is_passed_on_as_unknown() {
    let mut document = golden("status-ready");
    document["state"] = json!("hibernating");
    document["startup"]["state"] = json!("warming_up");
    document["transition"]["phase"] = json!("draining");

    let status: StatusDto = serde_json::from_value(document).unwrap();
    let passed_on = super::to_value(&status);

    assert_eq!(passed_on["state"], "unknown");
    assert_eq!(passed_on["startup"]["state"], "unknown");
    assert_eq!(passed_on["transition"]["phase"], "unknown");
    // And a client reads what it passed on as the same document.
    assert_eq!(
        serde_json::from_value::<StatusDto>(passed_on).unwrap(),
        status
    );
}

#[test]
fn a_null_where_the_type_has_no_option_reads_as_the_default() {
    let mut document = golden("status-ready");
    let model = document["model"].clone();
    // Two plain fields of the document, one of a nested type, one enum and one counter.
    document["fallback_model"] = Value::Null;
    document["lease"] = Value::Null;
    document["state"] = Value::Null;
    document["startup"]["elapsed_ms"] = Value::Null;
    document["hibernation"]["queued_requests"] = Value::Null;

    let status: StatusDto = serde_json::from_value(document).unwrap();

    assert_eq!(status.fallback_model, "");
    assert_eq!(status.lease, Default::default());
    assert_eq!(status.state, ProcessState::Unknown);
    assert_eq!(status.startup.as_ref().unwrap().elapsed_ms, 0);
    assert_eq!(status.hibernation.queued_requests, 0);
    assert_eq!(
        status.model,
        model.as_str().map(str::to_string),
        "the rest of the document is read"
    );

    let mut catalog = golden("models-catalog");
    catalog["default_model"] = Value::Null;
    catalog["models"][0]["context"] = Value::Null;
    catalog["models"][0]["available"] = Value::Null;
    catalog["models"][0]["capabilities"] = Value::Null;
    catalog["models"][0]["availability"] = Value::Null;

    let models: ModelsDto = serde_json::from_value(catalog).unwrap();

    assert_eq!(models.default_model, "");
    assert_eq!(models.models[0].context, 0);
    assert!(!models.models[0].available);
    assert!(models.models[0].capabilities.is_empty());
    assert_eq!(models.models[0].availability, Availability::Unknown);
    assert!(!models.models[1].key.is_empty(), "the next row is read");
}

#[test]
fn a_value_of_the_wrong_type_still_fails_the_document() {
    let mut document = golden("status-ready");
    document["startup"]["elapsed_ms"] = json!("slow");
    assert!(serde_json::from_value::<StatusDto>(document).is_err());
}
