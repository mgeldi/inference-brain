//! The memory preflight of a switch, as the cockpit shows it: the warning in the footer, the
//! "Start anyway?" question of a block, and what its answers do to the request.
//!
//! Every outcome here is what a daemon answered, handed to `action_finished` the way the loop
//! does it; no daemon is involved. The warning line and the `409` are the ones the daemon's own
//! writers produce (`launcher::preflight`, `control_protocol::outcome`), so that a reworded
//! sentence or a renamed code fails here and not on a user's screen.

use super::app_tests::{IDLE, LOADING, RUNNING, cockpit, now_at, render_rows};
use super::keys::{Command, Scope, dispatch};
use super::model::Phase;
use super::overlay_tests::{
    PROBE_ACTIVE, PROBE_FINISHED, box_text, enter, escape, ingest_fetched, press, with_probe,
};
use super::preflight::KEY_GUARD_MS;
use super::state::{Cockpit, Effect, HexEdit, Overlay, PriceEdit, ToastKind, TuneTab};
use crate::control_protocol::outcome;
use crate::launcher::preflight::{MemoryFacts, OVERRODE_TAIL, Preflight, PreflightVerdict};
use crate::protocol::preflight::PreflightFacts;
use crate::supervisor::SupervisorError;
use crate::tui::error::{TuiError, refusal};
use crate::tui::{ActionOutcome, DashboardData, PendingAction};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};

const MODEL: &str = "example-27b-mtp";
/// The name the catalog gives that key, which is what the box shows.
const NAME: &str = "Example 27B MTP5 · 200k";

fn verdict(verdict: PreflightVerdict) -> String {
    Preflight {
        model: MODEL.to_string(),
        verdict,
    }
    .report()
    .expect("a warning and a block have a line")
}

/// The daemon's line for a launch that may not fit.
fn warn_line() -> String {
    verdict(PreflightVerdict::Warn {
        estimate_mib: 45_000,
        free_mib: 32_000,
    })
}

/// The daemon's line for a launch that cannot fit.
fn block_line() -> String {
    verdict(PreflightVerdict::Block {
        weights_mib: 100_000,
        machine_mib: 92_000,
    })
}

/// The machine the two findings were measured against, and their figures: what the daemon writes
/// as its typed `preflight_facts` object, from the same verdict that wrote the line.
fn warning_facts() -> PreflightFacts {
    Preflight {
        model: MODEL.to_string(),
        verdict: PreflightVerdict::Warn {
            estimate_mib: 45_000,
            free_mib: 32_000,
        },
    }
    .facts(
        &MemoryFacts {
            vram_total_mib: Some(32_768),
            vram_free_mib: Some(32_000),
            ram_total_mib: Some(65_536),
            commit_free_mib: None,
            engine_holds_mib: None,
        },
        40_000 * 1_048_576,
    )
}

fn block_facts() -> PreflightFacts {
    Preflight {
        model: MODEL.to_string(),
        verdict: PreflightVerdict::Block {
            weights_mib: 100_000,
            machine_mib: 92_000,
        },
    }
    .facts(
        &MemoryFacts {
            vram_total_mib: Some(32_000),
            vram_free_mib: Some(30_000),
            ram_total_mib: Some(60_000),
            commit_free_mib: None,
            engine_holds_mib: Some(2_000),
        },
        100_000 * 1_048_576,
    )
}

/// The daemon's `409` for a switch that cannot fit, as the control route writes it.
fn blocked() -> TuiError {
    let error = SupervisorError::PreflightBlocked {
        model: MODEL.to_string(),
        weights_mib: 100_000,
        machine_mib: 92_000,
        facts: Box::new(block_facts()),
    };
    let (status, body) = outcome(Err(error.into()));
    refusal(status, &body)
}

/// A successful reply of a switch that carries the preflight's `line`.
fn reply_with(line: &str) -> Result<String, TuiError> {
    Ok(json!({"ok": true, "active_model": MODEL, "preflight": line}).to_string())
}

/// A successful reply that carries the line and the typed figures, as a daemon of this build
/// writes it.
fn reply_with_facts(line: &str, facts: &PreflightFacts) -> Result<String, TuiError> {
    Ok(
        json!({"ok": true, "active_model": MODEL, "preflight": line, "preflight_facts": facts})
            .to_string(),
    )
}

fn warning() -> Result<String, TuiError> {
    reply_with(&warn_line())
}

fn switch() -> PendingAction {
    PendingAction::Switch {
        model: MODEL.to_string(),
    }
}

fn anyway() -> PendingAction {
    PendingAction::SwitchAnyway {
        model: MODEL.to_string(),
    }
}

/// Hands the outcome of `action` to the cockpit, as `collect_action` does.
fn finished_with(cockpit: &mut Cockpit, action: PendingAction, result: Result<String, TuiError>) {
    cockpit.action_finished(Some(ActionOutcome { action, result }), now_at(0));
}

/// Hands the outcome of a plain switch to the cockpit.
fn finished(cockpit: &mut Cockpit, result: Result<String, TuiError>) {
    finished_with(cockpit, switch(), result);
}

/// A cockpit that has been refused a switch for memory and is asking.
fn asking() -> Cockpit {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, Err(blocked()));
    assert_eq!(cockpit.overlay, Overlay::Confirm(anyway()));
    cockpit
}

/// The loop's next look, `ms` after the box opened: a `y` that follows is the operator's own.
fn tick(cockpit: &mut Cockpit, ms: u64) {
    cockpit.on_tick(now_at(ms));
}

/// A cockpit asking, with the guard of its box behind it.
fn asking_past_the_guard() -> Cockpit {
    let mut cockpit = asking();
    tick(&mut cockpit, KEY_GUARD_MS);
    cockpit
}

/// The switch the picker asks for, with its question open.
fn asked_about_a_switch(cockpit: &mut Cockpit) {
    press(cockpit, "m");
    let target = cockpit
        .picker_rows()
        .iter()
        .position(|row| row.key == MODEL)
        .expect("the fixture lists the model");
    for _ in 0..target {
        press(cockpit, "j");
    }
    enter(cockpit);
    assert!(matches!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::Switch { .. })
    ));
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// The footer row of the screen, trimmed.
fn footer(cockpit: &Cockpit, width: u16, height: u16) -> String {
    let rows = render_rows(cockpit, width, height);
    rows[usize::from(height) - 1].trim().to_string()
}

/// The message part of the footer: what stands left of the key hints.
fn message(footer: &str) -> &str {
    footer.split("  ").next().unwrap_or(footer).trim_end()
}

// ---- the warning --------------------------------------------------------------------------

#[test]
fn a_switch_warning_shows_in_the_footer_as_a_warning() {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, warning());

    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Warn);
    assert_eq!(
        toast.text,
        "▲ example-27b-mtp may not fit: needs ~45000 MiB, 32000 MiB available"
    );
    assert_eq!(toast.expires, None, "no expiry, so no flash");
}

#[test]
fn a_switch_warning_stays_until_it_is_dismissed() {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, warning());

    // A tick well past a success toast's lifetime leaves it on screen; Esc clears it.
    cockpit.on_tick(now_at(60_000));
    assert_eq!(
        cockpit.toast.as_ref().expect("a toast").kind,
        ToastKind::Warn
    );
    escape(&mut cockpit);
    assert_eq!(cockpit.toast, None);
}

#[test]
fn the_warning_keeps_both_figures_in_whole_words_at_two_sizes() {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, warning());
    for (width, height) in [(105, 40), (80, 24)] {
        let footer = footer(&cockpit, width, height);
        assert_eq!(
            message(&footer),
            "▲ example-27b-mtp may not fit: needs ~45000 MiB, 32000 MiB available",
            "{width}×{height}: {footer}"
        );
    }
}

#[test]
fn a_warning_line_this_build_cannot_read_is_shown_as_the_daemon_wrote_it() {
    let mut cockpit = cockpit(RUNNING);
    finished(
        &mut cockpit,
        reply_with("model x may not fit: not enough room"),
    );

    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Warn);
    assert_eq!(toast.text, "▲ model x may not fit: not enough room");

    // Nothing is cut before the footer lays out: it cuts to the room it has.
    let long = format!(
        "model x may not fit: {}",
        "and the reasons are many, ".repeat(8)
    );
    finished(&mut cockpit, reply_with(&long));
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.text, format!("▲ {}", long.trim_end()));
}

#[test]
fn the_footer_shows_the_figures_of_the_object_and_not_those_of_the_words() {
    let mut cockpit = cockpit(RUNNING);
    // A daemon that reworded its sentence and states the figures beside it: the footer shows the
    // object's numbers, which are the ones a modal would draw the same rail from.
    let reworded = "model example-27b-mtp may not fit: it needs about 4 MiB of VRAM and 5 MiB are \
                    available to it";
    finished(&mut cockpit, reply_with_facts(reworded, &warning_facts()));

    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Warn);
    assert_eq!(
        toast.text,
        "▲ example-27b-mtp may not fit: needs ~45000 MiB, 32000 MiB available"
    );

    let reworded = "model example-27b-mtp cannot fit: its weights alone are 6 MiB and the machine \
                    has 7 MiB of VRAM and RAM together; the request overrode it";
    finished(&mut cockpit, reply_with_facts(reworded, &block_facts()));
    assert_eq!(
        cockpit.toast.clone().expect("a toast").text,
        "▲ example-27b-mtp started over the preflight: weights 100000 > 92000 MiB"
    );
}

#[test]
fn an_overridden_switch_says_it_started_over_the_preflight_with_its_figures() {
    let mut cockpit = asking_past_the_guard();
    assert_eq!(press(&mut cockpit, "y"), Effect::Start(anyway()));
    // The reply of the override is the daemon's line for the block, with its tail.
    finished_with(
        &mut cockpit,
        anyway(),
        reply_with(&format!("{}{OVERRODE_TAIL}", block_line())),
    );

    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Warn);
    assert_eq!(
        toast.text,
        "▲ example-27b-mtp started over the preflight: weights 100000 > 92000 MiB"
    );
    for (width, height) in [(105, 40), (80, 24)] {
        let footer = footer(&cockpit, width, height);
        assert_eq!(message(&footer), toast.text, "{width}×{height}: {footer}");
    }
}

#[test]
fn a_long_model_key_cuts_its_own_name_and_not_the_figures() {
    let key = "a-model-key-that-is-much-longer-than-any-name-the-footer-has-room-for";
    let mut cockpit = cockpit(RUNNING);
    let line = warn_line().replace(MODEL, key);
    cockpit.action_finished(
        Some(ActionOutcome {
            action: PendingAction::Switch {
                model: key.to_string(),
            },
            result: reply_with(&line),
        }),
        now_at(0),
    );

    let footer = footer(&cockpit, 80, 24);
    assert!(
        footer.contains("needs ~45000 MiB, 32000 MiB available"),
        "{footer}"
    );
    assert!(footer.contains('…'), "the name is cut: {footer}");
}

#[test]
fn a_plain_success_is_still_a_success() {
    let mut cockpit = cockpit(RUNNING);
    finished(
        &mut cockpit,
        Ok(format!(r#"{{"ok":true,"active_model":"{MODEL}"}}"#)),
    );
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Success);
    assert_eq!(toast.text, format!("✓ switch to {MODEL}"));
}

// ---- a newer error replaces the warning ----------------------------------------------------

/// The running fixture with one more event, `severity` and `id` as given.
fn running_with_event(id: u64, severity: &str, message: &str) -> DashboardData {
    let mut body: Value = serde_json::from_str(RUNNING).expect("a fixture");
    body["events"]["events"]
        .as_array_mut()
        .expect("the fixture has events")
        .push(json!({
            "id": id,
            "timestamp_ms": 1_893_499_300_000_u64,
            "kind": "crashed",
            "severity": severity,
            "message": message,
            "model": MODEL,
            "pid": 4242,
            "duration_ms": null
        }));
    DashboardData::from_dashboard(&body.to_string())
}

#[test]
fn a_newer_error_event_replaces_the_warning_at_80x24() {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, warning());
    assert!(footer(&cockpit, 80, 24).contains("may not fit"));

    cockpit.ingest(
        running_with_event(9, "error", "backend exited with code 137"),
        now_at(1_000),
    );

    assert_eq!(cockpit.toast, None, "the warning gave way");
    let footer = footer(&cockpit, 80, 24);
    assert!(footer.contains('✕'), "{footer}");
    assert!(footer.contains("backend exited"), "{footer}");
    assert!(!footer.contains("may not fit"), "{footer}");
}

#[test]
fn the_warning_stays_against_events_that_are_not_newer_errors() {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, warning());

    // The snapshot it was shown with, again; a newer note; and the daemon's own warning event.
    cockpit.ingest(DashboardData::from_dashboard(RUNNING), now_at(1_000));
    cockpit.ingest(running_with_event(9, "info", "a note"), now_at(2_000));
    cockpit.ingest(running_with_event(10, "warn", "a warning"), now_at(3_000));
    assert_eq!(
        cockpit.toast.as_ref().map(|toast| toast.kind),
        Some(ToastKind::Warn)
    );

    // An error that was already in the log when the warning went up is not newer than it.
    let mut old_error = cockpit_with_old_error();
    finished(&mut old_error, warning());
    old_error.ingest(running_with_event(5, "error", "old"), now_at(1_000));
    assert_eq!(
        old_error.toast.as_ref().map(|toast| toast.kind),
        Some(ToastKind::Warn)
    );
}

/// A running cockpit whose log already holds an error with id 5.
fn cockpit_with_old_error() -> Cockpit {
    let mut cockpit = cockpit(RUNNING);
    cockpit.ingest(running_with_event(5, "error", "old"), now_at(0));
    cockpit
}

#[test]
fn a_newer_error_toast_replaces_the_warning() {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, warning());
    finished_with(
        &mut cockpit,
        PendingAction::Restart,
        Err(refusal(
            409,
            r#"{"ok":false,"error":"transition already running"}"#,
        )),
    );

    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Error);
    assert!(
        toast.text.contains("transition already running"),
        "{}",
        toast.text
    );
}

#[test]
fn esc_is_offered_beside_the_warning_where_there_is_room() {
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, warning());

    let wide = footer(&cockpit, 105, 40);
    assert!(wide.contains("Esc dismiss"), "{wide}");
    // At 80 columns the message takes all the room, and Esc still dismisses it.
    let narrow = footer(&cockpit, 80, 24);
    assert!(!narrow.contains("Esc dismiss"), "{narrow}");
    assert!(narrow.contains("needs ~45000 MiB"), "{narrow}");
    escape(&mut cockpit);
    assert_eq!(cockpit.toast, None);
}

// ---- the block ------------------------------------------------------------------------------

#[test]
fn a_preflight_block_asks_to_start_anyway() {
    let cockpit = asking();

    let blocked = cockpit
        .preflight
        .blocked
        .clone()
        .expect("the finding is kept");
    assert_eq!(blocked.model, MODEL);
    let text = box_text(&cockpit);
    assert!(text.contains(NAME), "{text}");
    assert!(
        text.contains("cannot fit: its weights alone are 100000 MiB and the machine has 92000 MiB of VRAM and RAM together"),
        "{text}"
    );
    assert!(text.contains("Start anyway?"), "{text}");
    assert!(
        !text.contains("override"),
        "the command-line advice is left out: {text}"
    );
    assert!(!text.contains('✓'), "{text}");
}

#[test]
fn the_daemons_own_409_without_its_code_is_todays_error_toast() {
    // An older daemon: the same words, no `error_code`. Nothing is asked.
    let words = format!(
        "{}; send \"override\": true (ib switch --override) to start it anyway",
        block_line()
    );
    let body = json!({"ok": false, "error": words}).to_string();
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, Err(refusal(409, &body)));

    assert_eq!(cockpit.overlay, Overlay::None, "no question is asked");
    assert_eq!(cockpit.preflight.blocked, None);
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Error);
    assert!(
        toast.text.starts_with("✕ switch to example-27b-mtp: model"),
        "{}",
        toast.text
    );
}

#[test]
fn a_reworded_block_with_the_code_still_asks() {
    let body = json!({
        "ok": false,
        "error": "no room for this one",
        "error_code": "preflight_blocked"
    })
    .to_string();
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, Err(refusal(409, &body)));

    assert_eq!(cockpit.overlay, Overlay::Confirm(anyway()));
    let text = box_text(&cockpit);
    assert!(text.contains("no room for this one"), "{text}");
    assert!(text.contains("Start anyway?"), "{text}");
}

#[test]
fn any_other_409_keeps_todays_error_toast() {
    for (body, reason) in [
        (
            r#"{"ok":false,"error":"transition already running"}"#,
            "transition already running",
        ),
        (
            r#"{"ok":false,"error":"x cannot fit","error_code":"conflict"}"#,
            "x cannot fit",
        ),
        (
            "transition already running",
            "HTTP 409: transition already running",
        ),
    ] {
        let mut cockpit = cockpit(RUNNING);
        finished(&mut cockpit, Err(refusal(409, body)));
        let toast = cockpit.toast.clone().expect("a toast");
        assert_eq!(toast.kind, ToastKind::Error);
        assert_eq!(toast.text, format!("✕ switch to {MODEL}: {reason}"));
        assert_eq!(cockpit.overlay, Overlay::None, "no question is asked");
        assert_eq!(cockpit.preflight.blocked, None);
    }
}

#[test]
fn only_a_switch_can_be_asked_about() {
    // A block reply for an action that is not a switch, or for a switch that already overrode,
    // is the error toast: there is nothing to start anyway.
    for action in [
        PendingAction::Restart,
        PendingAction::Fallback,
        PendingAction::Stop,
        anyway(),
    ] {
        let mut cockpit = cockpit(RUNNING);
        finished_with(&mut cockpit, action.clone(), Err(blocked()));
        assert_eq!(cockpit.overlay, Overlay::None, "{action:?}");
        assert_eq!(cockpit.preflight.blocked, None, "{action:?}");
        let toast = cockpit.toast.clone().expect("a toast");
        assert_eq!(toast.kind, ToastKind::Error, "{action:?}");
    }
}

#[test]
fn a_warning_of_another_action_is_not_taken_over() {
    let mut cockpit = cockpit(RUNNING);
    finished_with(&mut cockpit, PendingAction::Restart, warning());
    assert_eq!(
        cockpit.toast.as_ref().map(|toast| toast.kind),
        Some(ToastKind::Success)
    );
}

#[test]
fn a_block_on_a_screen_that_draws_no_pop_up_is_the_error_toast() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.resize(40, 10);
    finished(&mut cockpit, Err(blocked()));
    assert_eq!(cockpit.overlay, Overlay::None, "no pop-up is drawn there");
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Error);
    assert!(toast.text.contains("cannot fit"), "{}", toast.text);
}

// ---- the keys of the question ---------------------------------------------------------------

#[test]
fn only_y_answers_yes_and_it_resends_the_switch_with_the_override() {
    let mut cockpit = asking_past_the_guard();
    assert_eq!(press(&mut cockpit, "y"), Effect::Start(anyway()));
    assert_eq!(cockpit.overlay, Overlay::None);
    assert_eq!(cockpit.preflight.blocked, None, "the question is answered");
}

#[test]
fn a_y_that_arrives_with_the_box_is_ignored() {
    // A double-tapped `y`, or the auto-repeat of one pressed for the switch question, lands on
    // the box the moment it opens. The box ignores it: nothing is sent, and its question and the
    // refusal it quotes stay.
    let mut cockpit = asking();
    tick(&mut cockpit, 100);
    assert_eq!(press(&mut cockpit, "y"), Effect::None, "y at +100 ms");
    assert_eq!(cockpit.overlay, Overlay::Confirm(anyway()), "the box stays");
    assert_eq!(
        cockpit
            .preflight
            .blocked
            .as_ref()
            .expect("the finding stays with the box")
            .model,
        MODEL,
        "y at +100 ms"
    );
    // The same key once the guard has passed is the answer.
    tick(&mut cockpit, 500);
    assert_eq!(
        press(&mut cockpit, "y"),
        Effect::Start(anyway()),
        "y at +500 ms"
    );
    assert_eq!(cockpit.overlay, Overlay::None);
    assert_eq!(cockpit.preflight.blocked, None, "the question is answered");
}

#[test]
fn the_guard_belongs_to_the_block_question_alone() {
    // An ordinary confirmation answers a `y` pressed in the same breath: only the box a block
    // opens has the guard.
    let mut cockpit = cockpit(RUNNING);
    asked_about_a_switch(&mut cockpit);
    assert_eq!(press(&mut cockpit, "y"), Effect::Start(switch()));
}

#[test]
fn enter_on_the_block_question_sends_nothing() {
    let mut cockpit = asking();

    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::None, "Enter answered no");
    assert_eq!(cockpit.preflight.blocked, None);
}

#[test]
fn a_held_enter_never_reaches_the_override() {
    // Enter loads on an idle daemon; the refusal arrives while the key is still down, and every
    // repeat lands on the question that has just opened.
    let mut cockpit = cockpit(IDLE);
    let load = cockpit.handle_key(key(KeyCode::Enter));
    let Effect::Start(action @ PendingAction::Switch { .. }) = load else {
        panic!("Enter loads the last model on an idle daemon: {load:?}");
    };
    finished_with(&mut cockpit, action, Err(blocked()));
    assert!(matches!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::SwitchAnyway { .. })
    ));

    for repeat in 0..5 {
        let effect = cockpit.handle_key(key(KeyCode::Enter));
        assert!(
            !matches!(effect, Effect::Start(PendingAction::SwitchAnyway { .. })),
            "repeat {repeat} started the model: {effect:?}"
        );
    }
}

#[test]
fn every_key_but_y_declines_or_waits() {
    for (name, event) in [
        ("n", key(KeyCode::Char('n'))),
        ("Esc", key(KeyCode::Esc)),
        ("Enter", key(KeyCode::Enter)),
    ] {
        let mut cockpit = asking();
        assert_eq!(cockpit.handle_key(event), Effect::None, "{name}");
        assert_eq!(cockpit.overlay, Overlay::None, "{name} answered no");
    }
    // Y is not y: the question stays open and nothing is sent. Nor does any other key answer it.
    for event in [
        key(KeyCode::Char('Y')),
        key(KeyCode::Char(' ')),
        key(KeyCode::Char('m')),
        key(KeyCode::Char('?')),
        key(KeyCode::Tab),
    ] {
        let mut cockpit = asking();
        assert_eq!(cockpit.handle_key(event), Effect::None, "{event:?}");
        assert_eq!(cockpit.overlay, Overlay::Confirm(anyway()), "{event:?}");
    }
}

#[test]
fn the_key_table_of_the_question_has_y_for_yes_and_the_rest_for_no() {
    assert_eq!(
        dispatch(Scope::ConfirmAnyway, key(KeyCode::Char('y'))),
        Some(Command::Yes)
    );
    for code in [KeyCode::Char('n'), KeyCode::Enter, KeyCode::Esc] {
        assert_eq!(
            dispatch(Scope::ConfirmAnyway, key(code)),
            Some(Command::No),
            "{code:?}"
        );
    }
    for code in [KeyCode::Char('Y'), KeyCode::Char('m'), KeyCode::Char('?')] {
        assert_eq!(dispatch(Scope::ConfirmAnyway, key(code)), None, "{code:?}");
    }
    // The ordinary question is as it was: Enter says yes.
    assert_eq!(
        dispatch(Scope::Confirm, key(KeyCode::Enter)),
        Some(Command::Yes)
    );
}

#[test]
fn an_ordinary_question_still_takes_enter_for_yes() {
    let mut cockpit = cockpit(RUNNING);
    asked_about_a_switch(&mut cockpit);
    assert_eq!(enter(&mut cockpit), Effect::Start(switch()));
}

#[test]
fn the_question_and_the_footer_name_the_keys_that_answer_it() {
    let cockpit = asking();
    let text = box_text(&cockpit);
    assert!(text.contains("y yes"), "{text}");
    assert!(text.contains("n / ⏎ / Esc no"), "{text}");
    assert!(!text.contains("y / ⏎"), "{text}");
    let footer = footer(&cockpit, 105, 40);
    assert!(footer.contains("y start anyway"), "{footer}");
    assert!(footer.contains("n ⏎ Esc no"), "{footer}");
}

#[test]
fn the_resend_names_the_model_that_was_sent_and_not_the_one_the_words_name() {
    // The words of the refusal name another model; the question and its resend are about the
    // switch that was sent.
    let words = block_line().replace(MODEL, "some-other-model");
    let body = json!({"ok": false, "error": words, "error_code": "preflight_blocked"});
    let mut cockpit = cockpit(RUNNING);
    finished(&mut cockpit, Err(refusal(409, &body.to_string())));

    assert_eq!(cockpit.overlay, Overlay::Confirm(anyway()));
    tick(&mut cockpit, KEY_GUARD_MS);
    assert_eq!(press(&mut cockpit, "y"), Effect::Start(anyway()));
}

// ---- the question may be stale --------------------------------------------------------------

#[test]
fn a_question_for_a_model_that_is_running_since_sends_nothing() {
    let running = cockpit(RUNNING)
        .vm
        .header
        .model
        .expect("the fixture runs a model");
    let mut cockpit = cockpit(IDLE);
    finished_with(
        &mut cockpit,
        PendingAction::Switch {
            model: running.clone(),
        },
        // The words name another model; the question follows the switch that was sent.
        Err(blocked()),
    );
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::SwitchAnyway { model: running })
    );
    // Meanwhile somebody started it from a shell.
    cockpit.ingest(DashboardData::from_dashboard(RUNNING), now_at(1_000));

    assert_eq!(press(&mut cockpit, "y"), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::None);
    let toast = cockpit.toast.clone().expect("a notice");
    assert!(toast.text.contains("is already loaded"), "{}", toast.text);
    assert_eq!(cockpit.preflight.blocked, None);
}

#[test]
fn a_question_about_a_model_that_is_loading_sends_nothing() {
    // A shell started the model: the daemon is loading it when `y` arrives, and the answer would
    // be a second start of the model that is on its way.
    let target = {
        let loaded = cockpit(LOADING);
        match &loaded.vm.phase {
            Phase::Loading(loading) => loading
                .target
                .clone()
                .expect("the loading fixture names the model it loads"),
            phase => panic!("the loading fixture is not loading: {phase:?}"),
        }
    };
    let mut cockpit = cockpit(LOADING);
    finished_with(
        &mut cockpit,
        PendingAction::Switch {
            model: target.clone(),
        },
        // The words name another model; the question follows the switch that was sent.
        Err(blocked()),
    );
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::SwitchAnyway { model: target })
    );
    tick(&mut cockpit, KEY_GUARD_MS);

    assert_eq!(press(&mut cockpit, "y"), Effect::None, "it is on its way");
    assert_eq!(cockpit.overlay, Overlay::None, "the box closes");
    let toast = cockpit.toast.clone().expect("a notice");
    assert!(toast.text.contains("is already loaded"), "{}", toast.text);
    assert_eq!(cockpit.preflight.blocked, None);
}

#[test]
fn a_question_without_its_finding_sends_nothing() {
    let mut cockpit = asking_past_the_guard();
    cockpit.preflight.blocked = None;

    assert_eq!(press(&mut cockpit, "y"), Effect::None);
    let toast = cockpit.toast.clone().expect("a notice");
    assert!(toast.text.contains("out of date"), "{}", toast.text);
}

#[test]
fn the_box_invents_no_reason_when_the_finding_is_gone() {
    let mut cockpit = asking();
    cockpit.preflight.blocked = None;

    let text = box_text(&cockpit);
    assert!(text.contains(&format!("{NAME} cannot fit.")), "{text}");
    assert!(text.contains("Start anyway?"), "{text}");
    assert!(!text.contains("weights"), "{text}");
}

// ---- the question arrives while something else is open --------------------------------------

#[test]
fn a_block_returns_to_the_pop_up_that_was_open_when_it_came() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    assert!(matches!(cockpit.overlay, Overlay::Tune(_)));
    finished(&mut cockpit, Err(blocked()));
    assert_eq!(cockpit.overlay, Overlay::Confirm(anyway()));

    assert_eq!(press(&mut cockpit, "n"), Effect::None);
    assert!(
        matches!(
            cockpit.overlay,
            Overlay::Tune(TuneTab::Modes | TuneTab::Probe)
        ),
        "no goes back to where the owner was: {:?}",
        cockpit.overlay
    );
}

#[test]
fn a_block_never_takes_over_a_text_field() {
    for field in ["filter", "price", "colour"] {
        let mut cockpit = cockpit(RUNNING);
        match field {
            "filter" => {
                press(&mut cockpit, "m");
                press(&mut cockpit, "/");
                assert!(cockpit.picker.filtering);
            }
            "price" => {
                press(&mut cockpit, "s");
                cockpit.settings.price_edit = Some(PriceEdit {
                    text: "1.2".to_string(),
                    invalid: false,
                });
            }
            _ => {
                press(&mut cockpit, "s");
                cockpit.settings.hex_edit = Some(HexEdit {
                    text: "#ab".to_string(),
                    invalid: false,
                });
            }
        }
        let open = cockpit.overlay.clone();

        finished(&mut cockpit, Err(blocked()));

        assert_eq!(cockpit.overlay, open, "{field}: the pop-up stays");
        assert_eq!(cockpit.preflight.blocked, None, "{field}");
        let toast = cockpit.toast.clone().expect("a toast");
        assert_eq!(
            toast.kind,
            ToastKind::Error,
            "{field}: the refusal is said, not asked"
        );
        // The field still has its text, and the next key goes into it.
        press(&mut cockpit, "7");
        let typed = match field {
            "filter" => cockpit.picker.filter.clone(),
            "price" => {
                cockpit
                    .settings
                    .price_edit
                    .clone()
                    .expect("still editing")
                    .text
            }
            _ => {
                cockpit
                    .settings
                    .hex_edit
                    .clone()
                    .expect("still editing")
                    .text
            }
        };
        assert!(typed.ends_with('7'), "{field}: {typed:?}");
    }
}

#[test]
fn a_block_never_replaces_another_question() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "S");
    assert_eq!(cockpit.overlay, Overlay::Confirm(PendingAction::Stop));

    finished(&mut cockpit, Err(blocked()));

    assert_eq!(cockpit.overlay, Overlay::Confirm(PendingAction::Stop));
    assert_eq!(cockpit.preflight.blocked, None);
    assert_eq!(
        cockpit.toast.as_ref().map(|toast| toast.kind),
        Some(ToastKind::Error)
    );
}

#[test]
fn no_of_the_block_question_sends_nothing_and_asks_once() {
    let mut cockpit = cockpit(RUNNING);
    asked_about_a_switch(&mut cockpit);
    // The question that was open when the refusal came is answered already: it was a yes.
    assert_eq!(press(&mut cockpit, "y"), Effect::Start(switch()));
    finished(&mut cockpit, Err(blocked()));
    assert_eq!(escape(&mut cockpit), Effect::None, "Esc answers no");
    assert_eq!(cockpit.overlay, Overlay::None, "nothing was started");
    assert_eq!(
        cockpit.preflight.blocked, None,
        "and the question is asked once"
    );
    assert_eq!(press(&mut cockpit, "y"), Effect::None, "nothing to answer");
}

#[test]
fn a_probe_finish_behind_the_block_question_is_offered_after_it() {
    // A context probe finishes while the "Start anyway?" box stands on the probe tab. The offer
    // does not open over the box — answering it would consume the refusal the box quotes — it
    // waits and arrives once the box is answered.
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    cockpit.handle_key(key(KeyCode::Tab));
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
    finished(&mut cockpit, Err(blocked()));
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(anyway()),
        "the box is over the tab"
    );

    ingest_fetched(&mut cockpit, &with_probe(PROBE_ACTIVE), 1_000, None, None);
    ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 2_000, None, None);

    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(anyway()),
        "the box is not stolen"
    );
    assert!(
        cockpit.preflight.blocked.is_some(),
        "and it keeps its refusal"
    );

    // Answering the box delivers the offer that waited, and going back from that offer returns
    // to the tab the whole time was spent on.
    assert_eq!(escape(&mut cockpit), Effect::None);
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ContextProbeApply),
        "the offer arrives after the box"
    );
    assert_eq!(press(&mut cockpit, "n"), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
}

// ---- on screen -----------------------------------------------------------------------------

/// The rows inside the open confirmation box, at this size: the text between the box's own
/// borders, so that what the dashboard shows beside it is not part of a row.
fn box_rows(cockpit: &Cockpit, width: u16, height: u16) -> Vec<String> {
    let rows = render_rows(cockpit, width, height);
    let top = rows
        .iter()
        .position(|row| row.contains("╭ Confirm"))
        .unwrap_or_else(|| panic!("no box on screen:\n{}", rows.join("\n")));
    let bottom = top
        + rows[top..]
            .iter()
            .position(|row| row.contains('╰'))
            .expect("the box closes");
    rows[top + 1..bottom]
        .iter()
        .map(|row| {
            let start = row.find('│').map_or(0, |at| at + '│'.len_utf8());
            let end = row.rfind('│').unwrap_or(row.len());
            row[start..end.max(start)].trim().to_string()
        })
        .collect()
}

#[test]
fn the_block_question_is_on_screen_in_whole_words_at_two_sizes() {
    let cockpit = asking();
    let text = format!(
        "{NAME} cannot fit: its weights alone are 100000 MiB and the machine has 92000 MiB of VRAM \
         and RAM together"
    );
    for (width, height) in [(105, 40), (80, 24)] {
        let rows = box_rows(&cockpit, width, height);
        let question: Vec<&str> = rows
            .iter()
            .take_while(|row| !row.contains("Start anyway?"))
            .map(String::as_str)
            .collect();
        assert!(
            !question.is_empty() && question.len() < rows.len(),
            "{width}×{height} shows no question: {rows:?}"
        );
        // Every row is a whole number of words and, joined, they are the whole sentence:
        // nothing cut mid-word and nothing dropped.
        assert_eq!(
            question.join(" "),
            text,
            "{width}×{height} does not wrap the block in whole words: {rows:?}"
        );
        assert!(rows.iter().any(|row| row == "Start anyway?"), "{rows:?}");
        assert!(
            rows.iter().any(|row| row == "y yes     n / ⏎ / Esc no"),
            "{width}×{height}: {rows:?}"
        );
    }
}

#[test]
#[ignore = "prints the rows of the preflight states for a person to read; nothing to assert"]
fn preflight_states_print_their_rows_for_review() {
    let show = |title: &str, cockpit: &Cockpit, width: u16, height: u16| {
        println!("---- {title} at {width}×{height} ----");
        for row in render_rows(cockpit, width, height) {
            println!("[{row}]");
        }
    };
    let block = asking();
    let mut warned = cockpit(RUNNING);
    finished(&mut warned, warning());
    let mut overridden = cockpit(RUNNING);
    finished_with(
        &mut overridden,
        anyway(),
        reply_with(&format!("{}{OVERRODE_TAIL}", block_line())),
    );
    for (width, height) in [(105, 40), (80, 24)] {
        show("the block question", &block, width, height);
        show("the warning", &warned, width, height);
        show("an accepted override", &overridden, width, height);
    }
}
