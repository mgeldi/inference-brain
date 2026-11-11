//! A switch is judged against the memory the new model will have, before the running model stops,
//! and every backend the supervisor spawns is made a likelier victim of the kernel's out-of-memory
//! killer than the daemon that supervises it.
//!
//! The route's half (`ask_for_switch`) runs as the route runs it: it weighs the weights file,
//! reads the card through the fake host (which answers what a test sets) and counts the device
//! memory of the outgoing primary as free. The backends are the fake servers of
//! `config_with_fake_server`; their weights are sparse files of the size a test needs.
//!
//! The reply is read as the control route writes it (`control_protocol::outcome`), so these tests
//! pin the sentence and the typed `preflight_facts` object that carries the same figures: the
//! refusal of a block is decided by the verdict, not by a figure, and every reply that has the
//! words has the figures — the warning, the override, whose own check measures the machine again,
//! and the switch that fell back to the fallback.

use super::*;
use crate::control_protocol::outcome as reply_of;
use crate::launch::projector::ProjectorBytes;
use crate::launcher::preflight::{MemoryFacts, OVERRODE_TAIL};
use crate::platform::host::CardMemory;
use crate::protocol::error::{ErrorBody, PREFLIGHT_BLOCKED};
use crate::protocol::preflight::PreflightFacts;
use crate::supervisor::{PreflightAsk, ask_for_switch};
use crate::sync::LockExt;
use crate::units::Mib;
use serde_json::Value;
use std::sync::Mutex;

pub(super) const SERVING: &str = "dense-test";
pub(super) const TARGET: &str = "moe-test";
const MIB: u64 = 1_048_576;
/// More than any machine's VRAM and RAM together.
pub(super) const TIB: u64 = 1 << 40;

fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(0)),
        extra_args: Vec::new(),
    }
}

/// A supervisor whose models keep every layer on the card (so that they are judged) and whose
/// `SERVING` and `TARGET` weigh `serving` and `target` bytes.
pub(super) fn supervisor(
    temp: &TempDir,
    log: &Path,
    serving: u64,
    target: u64,
) -> Mutex<Supervisor> {
    let mut config = config_with_fake_server(temp, &ready_script(log));
    for model in &mut config.models {
        model
            .args
            .extend(["-ngl", "99", "-fit", "off"].map(String::from));
    }
    for (key, bytes) in [(SERVING, serving), (TARGET, target)] {
        let weights = config
            .settings
            .model_dir
            .join(&config.model(key).unwrap().file);
        fs::File::create(weights)
            .and_then(|file| file.set_len(bytes))
            .expect("size the weights");
    }
    Mutex::new(Supervisor::with_terminal_output(config, None, false))
}

fn card(total: u64, free: u64) -> Result<CardMemory, GpuError> {
    Ok(CardMemory {
        total: Mib::from(total),
        free: Mib::from(free),
    })
}

/// What the fake host answers about the card and about what the running model holds.
pub(super) fn host_says(
    supervisor: &Mutex<Supervisor>,
    memory: fn() -> Result<CardMemory, GpuError>,
    held: fn(Pid) -> Option<(Mib, Mib)>,
) {
    let guard = supervisor.lock_recover();
    guard.fake().on_memory_mib(memory);
    guard.fake().on_release_sample(held);
}

fn roomy() -> Result<CardMemory, GpuError> {
    card(32_000, 30_000)
}
fn tight() -> Result<CardMemory, GpuError> {
    card(32_000, 100)
}
/// A 32000 MiB card with 9000 MiB free: the running model holds most of the rest.
fn busy() -> Result<CardMemory, GpuError> {
    card(32_000, 9_000)
}
pub(super) fn tiny() -> Result<CardMemory, GpuError> {
    card(10, 10)
}
fn holds_nothing(_: Pid) -> Option<(Mib, Mib)> {
    Some((Mib::from(0), Mib::from(0)))
}
fn holds_22000(_: Pid) -> Option<(Mib, Mib)> {
    Some((Mib::from(0), Mib::from(22_000)))
}
pub(super) fn holds_unknown(_: Pid) -> Option<(Mib, Mib)> {
    None
}

pub(super) fn start_serving(supervisor: &Mutex<Supervisor>, log: &Path) -> Pid {
    let mut guard = supervisor.lock_recover();
    guard
        .start_requested(request(SERVING), EventKind::Started)
        .unwrap();
    drop(guard);
    wait_for_launches(log, 1);
    supervisor
        .lock_recover()
        .current_pids()
        .0
        .expect("the serving model has a process")
}

/// The switch of the route: it asks the preflight first, then switches.
fn switch_to(
    supervisor: &Mutex<Supervisor>,
    model: &str,
    overridden: bool,
) -> Result<SwitchOutcome, ControlError> {
    let ask = ask_for_switch(supervisor, &request(model), overridden);
    supervisor
        .lock_recover()
        .switch_selected_model_outcome_checked(
            request(model),
            Credentials::BeforeStop,
            ask,
            EventKind::Switched,
        )
}

/// The memory a check was measured with.
fn memory_of(ask: PreflightAsk) -> MemoryFacts {
    match ask {
        PreflightAsk::Check { memory, .. } => *memory,
        PreflightAsk::Skip => panic!("the switch was not checked"),
    }
}

/// The recorded events of `kind`, oldest first, as `(severity, model, message)`.
fn events_of(supervisor: &Mutex<Supervisor>, kind: &str) -> Vec<(String, String, String)> {
    let events: Value = serde_json::from_str(&supervisor.lock_recover().events_json()).unwrap();
    let text = |value: &Value| value.as_str().unwrap_or("-").to_owned();
    events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == kind)
        .map(|event| {
            (
                text(&event["severity"]),
                text(&event["model"]),
                text(&event["message"]),
            )
        })
        .collect()
}

pub(super) fn unload(supervisor: &Mutex<Supervisor>) {
    supervisor.lock_recover().unload_outcome().unwrap();
}

#[test]
fn the_switch_reply_carries_the_warning_additively_and_an_event_is_recorded() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    start_serving(&supervisor, &log);
    // 100 MiB free and the running model holds 50: the estimate (64 + 2048 + the KV cache of
    // the context) exceeds the 150 MiB the new model gets, though its weights fit the machine.
    host_says(&supervisor, tight, |_| Some((Mib::from(0), Mib::from(50))));

    let outcome = switch_to(&supervisor, TARGET, false).unwrap();

    assert_eq!(outcome.active_model, TARGET);
    let line = outcome
        .preflight
        .clone()
        .expect("a warning rides the reply");
    assert!(
        line.contains(TARGET) && line.contains("150 MiB are available to it"),
        "{line}"
    );
    let reply = serde_json::to_value(&outcome).unwrap();
    assert_eq!(reply["preflight"], line.as_str());
    assert_eq!(
        reply["requested_model"], TARGET,
        "the existing keys are unchanged"
    );
    assert_eq!(
        events_of(&supervisor, "preflight_warning"),
        [("warn".to_owned(), TARGET.to_owned(), line)]
    );
    unload(&supervisor);
}

#[test]
fn a_launch_that_fits_or_is_not_judged_leaves_the_reply_as_it_was() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    start_serving(&supervisor, &log);

    // Fits: no key, no event.
    host_says(&supervisor, roomy, holds_nothing);
    let fits = switch_to(&supervisor, TARGET, false).unwrap();
    // A host that reports nothing: unknown, and unknown starts.
    host_says(&supervisor, || Err(GpuError::NoRows), holds_unknown);
    let unknown = switch_to(&supervisor, SERVING, false).unwrap();

    for outcome in [fits, unknown] {
        assert_eq!(outcome.preflight, None);
        assert_eq!(outcome.preflight_facts, None);
        let reply = serde_json::to_value(&outcome).unwrap();
        assert!(reply.get("preflight").is_none(), "{reply}");
        assert!(
            reply.get("preflight_facts").is_none(),
            "a check with nothing to say adds no key: {reply}"
        );
    }
    assert_eq!(events_of(&supervisor, "preflight_warning"), []);
    unload(&supervisor);
}

#[test]
fn a_big_to_big_switch_fits_after_the_running_model_has_let_go() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    // 20000 MiB each: the estimate is 25173 MiB, and only 9000 MiB are free while the running
    // model holds 22000 of the card.
    let supervisor = supervisor(&temp, &log, 20_000 * MIB, 20_000 * MIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, busy, holds_22000);
    let ask = ask_for_switch(&supervisor, &request(TARGET), false);
    assert_eq!(memory_of(ask).vram_free_mib, Some(31_000));

    let outcome = switch_to(&supervisor, TARGET, false).unwrap();

    assert_eq!(outcome.active_model, TARGET);
    assert_eq!(outcome.preflight, None, "the card is free once it stops");
    assert_eq!(events_of(&supervisor, "preflight_warning"), []);
    unload(&supervisor);
}

#[test]
fn a_same_model_switch_never_warns_more_than_a_cold_start() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 20_000 * MIB, 20_000 * MIB);
    // Cold: nothing runs and 31000 MiB are free.
    host_says(&supervisor, || card(32_000, 31_000), holds_unknown);
    let cold = memory_of(ask_for_switch(&supervisor, &request(SERVING), false));
    start_serving(&supervisor, &log);
    // Warm: the model holds 22000 of the card and 9000 are free.
    host_says(&supervisor, busy, holds_22000);

    let warm = memory_of(ask_for_switch(&supervisor, &request(SERVING), false));
    let outcome = switch_to(&supervisor, SERVING, false).unwrap();

    assert_eq!(warm.vram_free_mib, cold.vram_free_mib);
    assert_eq!(outcome.preflight, None);
    unload(&supervisor);
}

#[test]
fn a_held_amount_that_cannot_be_read_is_no_warning() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, tight, holds_unknown);
    let memory = memory_of(ask_for_switch(&supervisor, &request(TARGET), false));
    assert_eq!(
        (memory.vram_total_mib, memory.vram_free_mib),
        (Some(32_000), None)
    );

    let outcome = switch_to(&supervisor, TARGET, false).unwrap();

    assert_eq!(outcome.active_model, TARGET);
    assert_eq!(outcome.preflight, None);
    assert_eq!(events_of(&supervisor, "preflight_warning"), []);
    unload(&supervisor);
}

#[test]
fn a_block_refuses_with_a_409_and_the_old_model_keeps_serving() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, TIB);
    let serving_pid = start_serving(&supervisor, &log);
    // A 10 MiB card, and what the running model holds cannot be read: a block rests on the
    // totals, which a running model does not change.
    host_says(&supervisor, tiny, holds_unknown);

    let error =
        switch_to(&supervisor, TARGET, false).expect_err("weights that cannot fit are refused");

    let (status, body) = error.reply();
    assert_eq!(status, 409, "{body}");
    // The refusal says how to override it, and what does not fit.
    assert!(error.to_string().contains("\"override\": true"), "{error}");
    assert!(body.contains("1048576 MiB"), "{body}");
    // Nothing stopped, nothing started, no fallback.
    let guard = supervisor.lock_recover();
    assert_eq!(guard.current_pids().0, Some(serving_pid));
    assert!(crate::platform::process::group_alive(serving_pid));
    assert_eq!(guard.primary.model.as_deref(), Some(SERVING));
    assert!(guard.recovery.record().is_none());
    drop(guard);
    assert_eq!(launches(&log), 1);
    assert_eq!(events_of(&supervisor, "preflight_warning"), []);
    unload(&supervisor);
}

#[test]
fn override_true_bypasses_the_block() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, TIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, tiny, holds_unknown);

    let outcome = switch_to(&supervisor, TARGET, true).unwrap();

    assert_eq!(outcome.active_model, TARGET);
    let line = outcome
        .preflight
        .expect("an overridden block is still reported");
    assert!(
        line.contains("cannot fit") && line.ends_with("the request overrode it"),
        "{line}"
    );
    assert_eq!(
        supervisor.lock_recover().primary.model.as_deref(),
        Some(TARGET)
    );
    assert_eq!(events_of(&supervisor, "preflight_warning").len(), 1);
    unload(&supervisor);
}

#[test]
fn a_switch_that_cannot_be_judged_never_reads_the_gpu() {
    let gpu_calls = |supervisor: &Mutex<Supervisor>| {
        supervisor
            .lock_recover()
            .fake()
            .calls()
            .into_iter()
            .filter(|call| {
                matches!(
                    call,
                    fake_host::HostCall::MemoryMib
                        | fake_host::HostCall::FreeMib
                        | fake_host::HostCall::ReleaseSample { .. }
                )
            })
            .count()
    };
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");

    // An engine whose weights are not in VRAM (vLLM, like Strata and PolyStrata).
    let vllm = Mutex::new(Supervisor::with_terminal_output(
        test_config_with_fake_vllm(&temp),
        None,
        false,
    ));
    // A placeholder file (under 1 MiB), and a launch that offloads (llama.cpp with a layer count
    // below "all"; with no layer count the engine's fit fills the card and the launch is judged):
    // each in a directory of its own.
    let small = TempDir::new("supervisor");
    let placeholder = supervisor(&small, &log, 0, MIB - 1);
    let spills = TempDir::new("supervisor");
    let offloading = supervisor(&spills, &log, 0, 64 * MIB);
    {
        let mut guard = offloading.lock_recover();
        let mut config = guard.config_snapshot();
        for model in &mut config.models {
            model
                .args
                .retain(|arg| !["-ngl", "99", "-fit", "off"].contains(&arg.as_str()));
            model.args.extend(["-ngl", "20"].map(String::from));
        }
        guard.replace_config(config).unwrap();
    }
    for (supervisor, model) in [
        (&vllm, "qwen3.6-35b-a3b-vllm"),
        (&placeholder, TARGET),
        (&offloading, TARGET),
    ] {
        let ask = ask_for_switch(supervisor, &request(model), false);

        assert_eq!(ask, PreflightAsk::Skip, "{model}");
        assert_eq!(gpu_calls(supervisor), 0, "{model}");
    }
}

#[test]
fn a_switch_the_lifecycle_refuses_never_reads_the_gpu() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    host_says(&supervisor, roomy, holds_nothing);
    {
        let mut guard = supervisor.lock_recover();
        guard.start_fallback().unwrap();
    }
    wait_for_launches(&log, 1);
    supervisor
        .lock_recover()
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    let before = supervisor.lock_recover().fake().calls().len();

    let ask = ask_for_switch(&supervisor, &request(TARGET), false);

    assert_eq!(ask, PreflightAsk::Skip);
    assert_eq!(supervisor.lock_recover().fake().calls().len(), before);
}

#[test]
fn the_memory_is_read_through_the_gpu_seam() {
    let temp = TempDir::new("supervisor");
    let supervisor = supervisor(&temp, &temp.join("launches.log"), 0, 64 * MIB);
    let gpu = supervisor.lock_recover().gpu_probe();

    // The fake host answers that the card cannot be read: no VRAM figure, never a guess.
    let unreadable = MemoryFacts::sample(&*gpu, None);
    assert_eq!(
        (unreadable.vram_total_mib, unreadable.vram_free_mib),
        (None, None)
    );

    supervisor
        .lock_recover()
        .fake()
        .on_memory_mib(|| card(32_000, 1_500));
    let readable = MemoryFacts::sample(&*gpu, None);
    assert_eq!(
        (readable.vram_total_mib, readable.vram_free_mib),
        (Some(32_000), Some(1_500))
    );
}

#[test]
fn oom_score_adj_is_500_for_a_backend_process() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);

    let pid = start_serving(&supervisor, &log);

    // A refusal is only an event; a value of 0 is read with the event that says why.
    let refusals = events_of(&supervisor, "oom_score_adj_failed");
    assert_eq!(
        crate::platform::process::oom_score_adj(pid).unwrap(),
        500,
        "{refusals:?}"
    );
    assert!(
        supervisor
            .lock_recover()
            .fake()
            .calls()
            .contains(&fake_host::HostCall::OomScoreAdj { pid, adj: 500 })
    );
    // The daemon itself is not touched: it is the one that outlives the backend.
    let own = crate::platform::process::oom_score_adj(Pid::from(std::process::id())).unwrap();
    assert_ne!(own, 500);
    unload(&supervisor);
}

#[test]
fn an_oom_score_adj_failure_is_an_event_not_a_failed_start() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    supervisor
        .lock_recover()
        .fake()
        .on_oom_score_adj(|_, _| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)));

    let pid = start_serving(&supervisor, &log);

    assert_eq!(
        supervisor.lock_recover().primary.model.as_deref(),
        Some(SERVING)
    );
    assert!(crate::platform::process::group_alive(pid));
    let events = events_of(&supervisor, "oom_score_adj_failed");
    assert_eq!(events.len(), 1, "{events:?}");
    let (severity, model, message) = &events[0];
    assert_eq!((severity.as_str(), model.as_str()), ("warn", SERVING));
    assert!(
        message.contains("500") && message.contains(&pid.to_string()),
        "{message}"
    );
    unload(&supervisor);
}

/// The `preflight_facts` object a reply body carries, read the way a client reads it.
fn facts_of(body: &str) -> Option<PreflightFacts> {
    let value: Value = serde_json::from_str(body).expect("the route answers JSON");
    PreflightFacts::from_object(value.get("preflight_facts")?)
}

/// The body of the reply a switch of `supervisor` answers: the success of the route, or the
/// `409` of a refusal, as `control_protocol::outcome` writes the bytes.
fn reply_of_switch(supervisor: &Mutex<Supervisor>, model: &str, overridden: bool) -> (u16, String) {
    match switch_to(supervisor, model, overridden) {
        Ok(outcome) => reply_of(Ok(outcome)),
        Err(error) => reply_of(Err(error)),
    }
}

#[test]
fn the_409_carries_the_code_and_the_numbers() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, TIB);
    start_serving(&supervisor, &log);
    // A 10 MiB card, and what the running model holds cannot be read: the block rests on the
    // totals, and the free VRAM stays unknown.
    host_says(&supervisor, tiny, holds_unknown);

    let (status, body) = reply_of_switch(&supervisor, TARGET, false);

    assert_eq!(status, 409, "{body}");
    let refusal = ErrorBody::parse(&body).expect("error JSON");
    assert_eq!(refusal.error_code.as_deref(), Some(PREFLIGHT_BLOCKED));
    let facts = refusal
        .preflight_facts
        .expect("the numbers ride beside the words");
    assert_eq!(facts.model, TARGET);
    assert_eq!(facts.weights_mib, Some(TIB / MIB));
    assert_eq!(facts.vram_total_mib, Some(10));
    assert_eq!(
        facts.engine_holds_mib, None,
        "the read of the running model failed"
    );
    assert_eq!(
        facts.available_mib, None,
        "so what the new model gets is unknown"
    );
    assert_eq!(
        facts.estimate_mib, None,
        "a block rests on the totals, not on an estimate"
    );
    // The machine of the words is the two totals of the object.
    let ram = facts.ram_total_mib.expect("the host reports its RAM");
    assert_eq!(facts.machine_mib(), Some(10 + ram));
    assert!(
        refusal
            .error
            .contains(&format!("the machine has {} MiB", 10 + ram)),
        "{}",
        refusal.error
    );
    assert_eq!(
        facts_of(&body),
        Some(facts),
        "a client parses the object out of the body"
    );
    unload(&supervisor);
}

#[test]
fn the_warning_success_carries_the_object_the_words_state() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, tight, |_| Some((Mib::from(0), Mib::from(50))));

    let (status, body) = reply_of_switch(&supervisor, TARGET, false);
    let reply: Value = serde_json::from_str(&body).expect("the route answers JSON");

    assert_eq!(status, 200, "{body}");
    let line = reply["preflight"].as_str().expect("the warning line");
    let facts = facts_of(&body).expect("the same finding rides as a typed object");
    assert_eq!(facts.model, TARGET);
    assert_eq!(facts.weights_mib, Some(64));
    assert_eq!(facts.vram_total_mib, Some(32_000));
    assert_eq!(
        facts.available_mib,
        Some(150),
        "100 free plus the 50 the model holds"
    );
    assert_eq!(facts.engine_holds_mib, Some(50));
    let estimate = facts.estimate_mib.expect("a warning states its estimate");
    assert!(
        line.contains(&format!("about {estimate} MiB"))
            && line.contains("150 MiB are available to it"),
        "the object's figures are the sentence's: {line}"
    );
    let ram = facts.ram_total_mib.expect("the host reports its RAM");
    assert_eq!(facts.machine_mib(), Some(32_000 + ram));
    unload(&supervisor);
}

/// The card the fake host answers for the asks of one test: the first ask is the check that
/// refuses, every later ask is the check of the request that overrode it. A `fn` answer cannot
/// capture, so the count stands in the test's own static; only this test reads it.
static ASKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn a_card_that_moves() -> Result<CardMemory, GpuError> {
    if ASKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
        card(32_000, 100)
    } else {
        card(10_000, 5_000)
    }
}

/// The override is a second request, and the second request measures the machine again: the two
/// replies carry the object of their own check. What is the same is its **keys** and the finding
/// they state — the model and the weights on disk — and what is the check's own is every figure
/// of the machine, which moves between two readings.
#[test]
fn the_override_is_its_own_check_and_carries_the_same_keys() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, TIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, a_card_that_moves, holds_nothing);
    ASKS.store(0, std::sync::atomic::Ordering::Relaxed);

    let (refused_status, refused) = reply_of_switch(&supervisor, TARGET, false);
    let (accepted_status, accepted) = reply_of_switch(&supervisor, TARGET, true);

    assert_eq!(refused_status, 409, "{refused}");
    assert_eq!(accepted_status, 200, "{accepted}");
    let keys = |body: &str| -> Vec<String> {
        serde_json::from_str::<Value>(body).expect("the route answers JSON")["preflight_facts"]
            .as_object()
            .expect("both replies carry the object")
            .keys()
            .cloned()
            .collect()
    };
    assert_eq!(
        keys(&refused),
        keys(&accepted),
        "the same keys on the refusal and on the reply that overrode it"
    );
    let refusal = facts_of(&refused).expect("the refusing check measured a machine");
    let overruled = facts_of(&accepted).expect("and so did the check of the override");
    assert_eq!(
        (refusal.model.as_str(), refusal.weights_mib),
        (TARGET, Some(TIB / MIB)),
        "the finding is of the launch, and its weights are the file on disk"
    );
    assert_eq!(overruled.model, refusal.model);
    assert_eq!(overruled.weights_mib, refusal.weights_mib);
    assert_eq!(
        (refusal.vram_total_mib, refusal.available_mib),
        (Some(32_000), Some(100)),
        "the first reading"
    );
    assert_eq!(
        (overruled.vram_total_mib, overruled.available_mib),
        (Some(10_000), Some(5_000)),
        "the override's figures are its own measuring, not the refusal's"
    );
    unload(&supervisor);
}

#[test]
fn override_true_still_starts_it() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, TIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, tiny, holds_unknown);

    let (status, body) = reply_of_switch(&supervisor, TARGET, true);
    let reply: Value = serde_json::from_str(&body).expect("the route answers JSON");

    assert_eq!(status, 200, "{body}");
    assert_eq!(
        reply["active_model"], TARGET,
        "the override opened the door"
    );
    let line = reply["preflight"]
        .as_str()
        .expect("and said what it overrode");
    assert!(line.ends_with(OVERRODE_TAIL), "{line}");
    assert_eq!(
        facts_of(&body).map(|facts| facts.weights_mib),
        Some(Some(TIB / MIB)),
        "the numbers of the block it overrode"
    );
    assert_eq!(
        supervisor.lock_recover().primary.model.as_deref(),
        Some(TARGET)
    );
    unload(&supervisor);
}

/// The arm of a switch that answers with the fallback: the finding of the check that ran rides
/// that reply as its words **and** as its figures, and both name the model the switch asked for,
/// not the fallback that came up in its place. The reply's contract — `preflight_facts` is absent
/// exactly when `preflight` is — holds on this arm, which is the one that has no finding of its
/// own to write.
#[test]
fn a_fallback_after_a_warning_answers_with_the_line_and_the_figures() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    // The target passes every check and then cannot be exec'd: the start fails after the old
    // model is gone, so the fallback serves.
    let unspawnable = temp.join("unspawnable-backend");
    write_fake_server(&unspawnable, "#!/no-such-interpreter-for-inference-test\n");
    {
        let mut guard = supervisor.lock_recover();
        set_model_backend_program(&mut guard.config, TARGET, unspawnable);
    }
    start_serving(&supervisor, &log);
    // 100 MiB free and the running model holds 50: the target's 64 MiB of weights warn.
    host_says(&supervisor, tight, |_| Some((Mib::from(0), Mib::from(50))));

    let outcome = switch_to(&supervisor, TARGET, false).expect("the fallback answers the switch");
    let (status, body) = reply_of(Ok(outcome));

    assert_eq!(status, 200, "{body}");
    let reply: Value = serde_json::from_str(&body).expect("the route answers JSON");
    assert_eq!(reply["requested_model"], TARGET);
    assert_eq!(
        reply["active_model"], FALLBACK_MODEL_KEY,
        "the start failed after the stop point, so the fallback serves"
    );
    let line = reply["preflight"]
        .as_str()
        .expect("the warning rides the reply of the arm that fell back");
    assert!(
        line.contains(TARGET) && line.contains("150 MiB are available to it"),
        "{line}"
    );
    let facts = facts_of(&body).expect("and so do the figures the line was written from");
    assert_eq!(facts.model, TARGET, "the finding names the requested model");
    assert_ne!(
        facts.model,
        reply["active_model"].as_str().unwrap_or_default(),
        "not the fallback that came up in its place"
    );
    assert_eq!(facts.weights_mib, Some(64));
    assert_eq!(facts.engine_holds_mib, Some(50));
    unload(&supervisor);
}

/// The fixture's vision model, which names a projector.
const VISION: &str = FALLBACK_MODEL_KEY;

/// `supervisor()` whose vision model weighs 64 MiB on the card and names a projector of
/// `projector` bytes.
fn vision_supervisor(temp: &TempDir, log: &Path, projector: u64) -> Mutex<Supervisor> {
    let supervisor = supervisor(temp, log, 0, 64 * MIB);
    for (file, bytes) in [("model.gguf", 64 * MIB), ("mmproj.gguf", projector)] {
        fs::File::create(temp.join("models/vision").join(file))
            .and_then(|file| file.set_len(bytes))
            .expect("size a file of the vision model");
    }
    supervisor
}

#[test]
fn a_projector_the_card_holds_is_part_of_what_a_switch_is_judged_with() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = vision_supervisor(&temp, &log, 4_096 * MIB);
    host_says(&supervisor, tight, holds_nothing);

    // The route weighs the projector beside the weights, outside the lock.
    let PreflightAsk::Check {
        projector,
        weights_bytes,
        ..
    } = ask_for_switch(&supervisor, &request(VISION), false)
    else {
        panic!("the switch was not checked");
    };
    assert_eq!(weights_bytes, 64 * MIB);
    assert_eq!(projector, ProjectorBytes::Known(4_096 * MIB));

    // And the warning states the figure the row of the same launch states, projector included.
    let outcome = switch_to(&supervisor, VISION, false).unwrap();
    let line = outcome
        .preflight
        .expect("a 4 GiB projector does not fit the 100 MiB the card has free");
    let listed: Value = serde_json::from_str(&supervisor.lock_recover().models_json()).unwrap();
    let estimate = listed["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == VISION)
        .and_then(|row| row["vram_estimate_mib"].as_u64())
        .expect("the row states its estimate");
    assert!(
        estimate >= 64 + 2_048 + 4_096,
        "the weights, the allowance and the projector are in the row: {estimate}"
    );
    assert!(
        line.contains(&format!("needs about {estimate} MiB")),
        "the switch and the row state one figure for one launch: {line}"
    );
    unload(&supervisor);
}

#[test]
fn a_projector_that_is_not_there_is_refused_before_the_memory_is_asked() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = vision_supervisor(&temp, &log, 4_096 * MIB);
    fs::remove_file(temp.join("models/vision/mmproj.gguf")).expect("remove the projector");
    host_says(&supervisor, tight, holds_nothing);

    // The launch's own check stops it (the artifact is missing), so no memory is measured for it
    // and no warning about a figure that cannot be weighed rides a reply.
    assert_eq!(
        ask_for_switch(&supervisor, &request(VISION), false),
        PreflightAsk::Skip
    );
}
