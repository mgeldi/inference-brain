//! WIN-259: a gate that says asleep over the model that runs is put back on that model, and the
//! states other writers own are left alone.
use super::tests::{fixture, remembered_target};
use super::*;

fn named(model: &str) -> RememberedTarget {
    let mut target = remembered_target();
    target.command.model_key = model.into();
    target
}

#[test]
fn a_stale_sleeping_word_is_replaced_by_the_launch_that_runs() {
    let (state, _) = fixture();
    state.loading(named("refused-probe"));
    state.return_to_sleep();
    assert_eq!(state.phase(), Phase::Sleeping);

    assert!(state.adopt_running(named("serving")));

    assert_eq!(state.phase(), Phase::Loaded);
    assert_eq!(state.target().unwrap().command.model_key, "serving");
    assert!(state.status().blocked_reason.is_none());
}

#[test]
fn a_fence_a_lease_and_a_stop_keep_their_own_word() {
    let (state, _) = fixture();
    state.block(Phase::Leased, BlockReason::GpuLeaseActive, false);
    assert!(!state.adopt_running(named("serving")));
    assert_eq!(state.phase(), Phase::Leased);

    let (state, _) = fixture();
    state.block(Phase::Stopped, BlockReason::ManuallyUnloaded, false);
    assert!(!state.adopt_running(named("serving")));
    assert_eq!(state.phase(), Phase::Stopped);

    let (state, _) = fixture();
    let SwitchFence::Fenced(_fence) =
        state.reserve_switch(Port::from(8081), "other", None, Duration::ZERO)
    else {
        panic!("the loaded fixture takes a fence");
    };
    assert!(!state.adopt_running(named("serving")));
    assert_eq!(state.target().unwrap().command.model_key, "fixture");
}

/// A wake claimed for the model the gate slept on, while another model already runs: the gate
/// moves to the model that runs with a new epoch, so the waiter hears the authority moved and is
/// routed again rather than forwarded to a model it did not name. The same model keeps the epoch.
#[test]
fn a_wake_claimed_for_one_model_is_not_forwarded_to_another() {
    let (state, _) = fixture();
    state.loading(named("asleep"));
    state.return_to_sleep();
    let mut waiting = state.admit(Port::from(8081)).unwrap();
    assert!(waiting.claim_wake().unwrap().is_some());

    assert!(state.adopt_running(named("serving")));

    assert!(
        waiting.try_start().is_err(),
        "the wake for `asleep` is not served by `serving`"
    );

    let (state, _) = fixture();
    state.loading(named("same"));
    state.return_to_sleep();
    let mut waiting = state.admit(Port::from(8081)).unwrap();
    assert!(waiting.claim_wake().unwrap().is_some());
    assert!(state.adopt_running(named("same")));
    assert!(
        waiting.try_start().unwrap().is_some(),
        "the model it named runs"
    );
}
