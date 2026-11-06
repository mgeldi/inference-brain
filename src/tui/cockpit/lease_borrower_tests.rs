//! A GPU lease whose borrower is a coordinator: its children hold the card, none of the daemon's own
//! models is loaded, and the daemon's transition record still names the model last asked for. The
//! cockpit books what the borrower's processes hold as the borrower's loan, not as other apps, says
//! the lease first, and shows the model last asked for apart, as "not loaded".

use super::app_tests::{LENT, cockpit, render, render_rows};
use super::loans::Loan;
use super::model::{Lent, Phase, ViewModel};
use crate::tui::{AppState, DashboardData};
use serde_json::{Value, json};

const NOW_MS: u64 = 1_893_499_200_000;

/// The synthetic dashboard of a borrower: `voice-agent` holds the lease with PID 5000, which holds no
/// memory itself; its engine (5100) and its speech process (5200) are marked as its own; the desktop
/// compositor is nobody's; the transition record still names `example-27b-awq`.
fn borrower() -> Value {
    let mut value: Value = serde_json::from_str(LENT).expect("a fixture is JSON");
    value["status"]["lease"]["holders"] = json!([{
        "id": "l1", "holder": "voice-agent", "pid": 5000,
        "reason": "synthetic voice session", "since_ms": 1_893_498_600_000_u64,
    }]);
    value["gpu"]["memory_used_mib"] = json!(6144 + 2048 + 512);
    value["gpu"]["memory_free_mib"] = json!(32_768 - 6144 - 2048 - 512);
    value["gpu"]["processes"] = json!([
        {"pid": 5100, "name": "strata-engine", "used_mib": 6144, "is_model": false, "lease_holder": "voice-agent"},
        {"pid": 5200, "name": "tts-worker", "used_mib": 2048, "is_model": false, "lease_holder": "voice-agent"},
        {"pid": 100, "name": "compositor", "used_mib": 512, "is_model": false},
    ]);
    value
}

fn model_of(value: &Value) -> ViewModel {
    let mut state = AppState::loading();
    state.ingest(DashboardData::from_dashboard(&value.to_string()));
    ViewModel::build(&state, NOW_MS)
}

fn lent_of(model: &ViewModel) -> &Lent {
    match &model.phase {
        Phase::Lent(lent) => lent,
        other => panic!("expected a lent phase, got {other:?}"),
    }
}

fn loan(holder: &str, mib: u64) -> Loan {
    Loan {
        holder: holder.to_string(),
        mib,
    }
}

#[test]
fn the_children_of_a_borrower_are_its_loan_and_not_other_apps() {
    let model = model_of(&borrower());
    let gpu = model.gpu.as_ref().expect("gpu");
    let lent = lent_of(&model);

    assert_eq!(gpu.loans, [loan("voice-agent", 6144 + 2048)]);
    assert_eq!(lent.held_mib, Some(8192));
    let others: Vec<(&str, u64)> = gpu
        .others
        .iter()
        .map(|holder| (holder.name.as_deref().expect("a name"), holder.mib))
        .collect();
    assert_eq!(others, [("compositor", 512)]);
    assert_eq!(gpu.others_rest_mib, 0);
    // The card has that much less room whoever holds it: a model's fit counts the loan.
    assert_eq!(model.other_holders_mib, 8192 + 512);
}

#[test]
fn the_model_last_asked_for_is_a_record_while_the_borrower_holds_the_card() {
    let model = model_of(&borrower());
    let lent = lent_of(&model);

    assert_eq!(lent.last_requested.as_deref(), Some("example-27b-awq"));
    // The header names no model: none is loaded.
    assert_eq!(model.header.model, None);
    assert_eq!(model.header.display, None);
}

#[test]
fn a_model_that_is_loaded_beside_the_lease_is_the_models_and_nothing_is_last_asked_for() {
    let mut value = borrower();
    value["status"]["model"] = json!("example-27b-awq");
    let model = model_of(&value);
    let lent = lent_of(&model);

    assert_eq!(lent.last_requested, None);
    assert_eq!(model.header.model.as_deref(), Some("example-27b-awq"));
    // The loan is still the borrower's.
    assert_eq!(lent.held_mib, Some(8192));
}

#[test]
fn no_model_is_last_asked_for_when_the_daemon_was_never_asked() {
    let mut value = borrower();
    value["transition"]["requested_model"] = Value::Null;
    value["status"]["transition"]["requested_model"] = Value::Null;
    let model = model_of(&value);

    assert_eq!(lent_of(&model).last_requested, None);
}

#[test]
fn the_remembered_model_comes_before_the_failed_one_and_the_record() {
    let mut value = borrower();
    value["status"]["hibernation"]["remembered_model"] = json!("example-8b");
    value["status"]["recovery"] = json!({
        "failed_model": "example-27b-awq", "cause": "unexpected_exit",
        "action": "stayed_stopped", "fallback_model": null,
    });
    assert_eq!(
        lent_of(&model_of(&value)).last_requested.as_deref(),
        Some("example-8b")
    );

    value["status"]["hibernation"]["remembered_model"] = Value::Null;
    value["status"]["recovery"]["failed_model"] = json!("example-14b");
    assert_eq!(
        lent_of(&model_of(&value)).last_requested.as_deref(),
        Some("example-14b")
    );

    // The daemon writes `unknown` for a model it could not name: that is no name.
    value["status"]["recovery"]["failed_model"] = json!("unknown");
    assert_eq!(
        lent_of(&model_of(&value)).last_requested.as_deref(),
        Some("example-27b-awq")
    );
}

#[test]
fn an_older_daemon_that_marks_nothing_leaves_the_holders_own_process_by_pid() {
    // The fixture of the lease: the holder's own process (5000) holds the memory, nothing is marked.
    let model = model_of(&serde_json::from_str(LENT).expect("a fixture is JSON"));
    let gpu = model.gpu.as_ref().expect("gpu");

    assert_eq!(gpu.loans, [loan("render-job", 8192)]);
    assert_eq!(lent_of(&model).held_mib, Some(8192));
    assert!(
        gpu.others
            .iter()
            .all(|holder| holder.name.as_deref() != Some("render-job")),
        "the holder is not among the others: {:?}",
        gpu.others
    );
    assert!(model.other_holders_mib >= 8192);
}

#[test]
fn a_process_with_the_holders_name_but_no_mark_is_not_its_loan() {
    let mut value = borrower();
    value["gpu"]["processes"] = json!([
        {"pid": 5100, "name": "strata-engine", "used_mib": 6144, "is_model": false, "lease_holder": "voice-agent"},
        // Likeness of names attributes nothing, and neither does a mark of a holder that is gone.
        {"pid": 6000, "name": "voice-agent", "used_mib": 700, "is_model": false},
        {"pid": 6100, "name": "batch", "used_mib": 300, "is_model": false, "lease_holder": "former-holder"},
    ]);
    let model = model_of(&value);
    let gpu = model.gpu.as_ref().expect("gpu");

    assert_eq!(gpu.loans, [loan("voice-agent", 6144)]);
    let others: Vec<(&str, u64)> = gpu
        .others
        .iter()
        .map(|holder| (holder.name.as_deref().expect("a name"), holder.mib))
        .collect();
    assert_eq!(others, [("voice-agent", 700), ("batch", 300)]);
}

#[test]
fn two_holders_get_one_loan_each_and_no_process_is_counted_twice() {
    let mut value = borrower();
    value["status"]["lease"]["holders"] = json!([
        {"id": "l1", "holder": "voice-agent", "pid": 5000, "reason": null, "since_ms": 5},
        {"id": "l2", "holder": "voice-agent", "pid": 5001, "reason": null, "since_ms": 6},
        {"id": "l3", "holder": "render-job", "pid": 5300, "reason": null, "since_ms": 7},
        {"id": "l4", "holder": "idle-holder", "pid": 5400, "reason": null, "since_ms": 8},
    ]);
    value["gpu"]["processes"] = json!([
        {"pid": 5100, "name": "strata-engine", "used_mib": 6144, "is_model": false, "lease_holder": "voice-agent"},
        {"pid": 5200, "name": "tts-worker", "used_mib": 2048, "is_model": false, "lease_holder": "voice-agent"},
        {"pid": 5300, "name": "blender", "used_mib": 1000, "is_model": false},
        {"pid": 100, "name": "compositor", "used_mib": 512, "is_model": false},
    ]);
    let model = model_of(&value);
    let gpu = model.gpu.as_ref().expect("gpu");

    // Holders appear in the order they asked; one that holds nothing has no loan.
    assert_eq!(
        gpu.loans,
        [loan("voice-agent", 8192), loan("render-job", 1000)]
    );
    assert_eq!(lent_of(&model).held_mib, Some(9192));
    assert_eq!(gpu.others.len(), 1);
    assert_eq!(model.other_holders_mib, 9192 + 512);
}

#[test]
fn a_daemon_that_lists_no_processes_names_no_loan() {
    let mut value = borrower();
    value["gpu"]["processes"] = Value::Null;
    let model = model_of(&value);
    let gpu = model.gpu.as_ref().expect("gpu");

    assert!(gpu.loans.is_empty() && gpu.others.is_empty());
    assert_eq!(lent_of(&model).held_mib, None);
    // The memory beyond the model's is still unavailable.
    assert_eq!(model.other_holders_mib, 6144 + 2048 + 512);
}

#[test]
fn the_screen_says_the_lease_first_the_loan_in_the_gpu_row_and_the_record_apart() {
    let screen = render(&cockpit(&borrower().to_string()), 120, 40);

    for wanted in [
        "◌ GPU LENT",
        "GPU lent to voice-agent since",
        "8.0 GiB on loan",
        "G take back",
        "last requested: Example 27B AWQ",
        "· not loaded",
        "voice-agent (loan) 8.0",
        "compositor 0.5",
    ] {
        assert!(screen.contains(wanted), "no {wanted:?} in\n{screen}");
    }
    // The children are not booked as apps of their own.
    for unwanted in ["strata-engine", "tts-worker"] {
        assert!(!screen.contains(unwanted), "{unwanted:?} in\n{screen}");
    }
}

#[test]
fn the_record_is_below_the_lease_and_never_in_the_header() {
    let rows = render_rows(&cockpit(&borrower().to_string()), 120, 40);

    assert!(
        !rows[0].contains("Example 27B"),
        "the header names a model that is not loaded: {}",
        rows[0]
    );
    let lent_row = rows
        .iter()
        .position(|row| row.contains("GPU lent to voice-agent"))
        .expect("the lease is said");
    let record_row = rows
        .iter()
        .position(|row| row.contains("last requested"))
        .expect("the record is said");
    assert!(lent_row < record_row, "{}", rows.join("\n"));
}

#[test]
fn a_loaded_model_beside_the_lease_says_no_last_requested_model() {
    let mut value = borrower();
    value["status"]["model"] = json!("example-27b-awq");
    let screen = render(&cockpit(&value.to_string()), 120, 40);

    assert!(screen.contains("GPU lent to voice-agent since"), "{screen}");
    assert!(!screen.contains("last requested"), "{screen}");
    assert!(!screen.contains("not loaded"), "{screen}");
}

#[test]
fn a_narrow_terminal_still_says_who_has_the_card_and_never_a_half_word() {
    for width in [60_u16, 80] {
        let screen = render(&cockpit(&borrower().to_string()), width, 30);
        assert!(
            screen.contains("GPU lent to voice-agent"),
            "{width}\n{screen}"
        );
        assert!(!screen.contains("strata-engine"), "{width}\n{screen}");
    }
}
