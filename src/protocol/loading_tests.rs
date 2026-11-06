//! `StatusDto::is_loading`: the one answer to "is a model on its way up or down" the tray and
//! the cockpit share, against every startup state and every transition phase.
use super::status::{
    ProcessState, StartupDto, StartupState, StatusDto, TransitionDto, TransitionPhase,
};

fn status(
    state: ProcessState,
    startup: Option<StartupState>,
    phase: Option<TransitionPhase>,
) -> StatusDto {
    StatusDto {
        state,
        startup: startup.map(|state| StartupDto {
            state,
            ..StartupDto::default()
        }),
        transition: phase.map(|phase| TransitionDto {
            phase,
            ..TransitionDto::default()
        }),
        ..StatusDto::default()
    }
}

/// Every word the daemon writes, and the one it does not know.
fn startup_words() -> Vec<StartupState> {
    let mut words = StartupState::KNOWN.to_vec();
    words.push(StartupState::Unknown);
    words
}

fn phase_words() -> Vec<TransitionPhase> {
    let mut words = TransitionPhase::KNOWN.to_vec();
    words.push(TransitionPhase::Unknown);
    words
}

#[test]
fn the_words_cover_seven_startup_states_and_nine_transition_phases() {
    assert_eq!(StartupState::KNOWN.len(), 7);
    assert_eq!(TransitionPhase::KNOWN.len(), 9);
}

#[test]
fn a_running_process_is_loading_until_its_launch_is_ready() {
    for startup in startup_words() {
        for phase in phase_words() {
            let status = status(ProcessState::Running, Some(startup), Some(phase));
            assert_eq!(
                status.is_loading(),
                !startup.is_ready() || phase.is_moving(),
                "running, startup {startup}, phase {phase}"
            );
        }
    }
}

#[test]
fn a_process_that_is_not_up_is_loading_only_while_a_start_or_a_stop_is_in_flight() {
    for process in [ProcessState::Stopped, ProcessState::Crashed] {
        for startup in startup_words() {
            for phase in phase_words() {
                let status = status(process, Some(startup), Some(phase));
                assert_eq!(
                    status.is_loading(),
                    phase.is_moving(),
                    "{process}, startup {startup}, phase {phase}"
                );
            }
        }
    }
}

#[test]
fn a_status_without_a_launch_or_a_transition_reads_by_the_process_alone() {
    assert!(status(ProcessState::Running, None, None).is_loading());
    assert!(!status(ProcessState::Stopped, None, None).is_loading());
    assert!(!status(ProcessState::Crashed, None, None).is_loading());
}

#[test]
fn a_transition_document_held_apart_decides_for_the_transition() {
    let ready = status(ProcessState::Running, Some(StartupState::Ready), None);
    assert!(!ready.is_loading());
    for phase in phase_words() {
        let transition = TransitionDto {
            phase,
            ..TransitionDto::default()
        };
        assert_eq!(
            ready.is_loading_in(Some(&transition)),
            phase.is_moving(),
            "phase {phase}"
        );
    }
    assert!(!ready.is_loading_in(None));
}

#[test]
fn the_phase_in_the_status_is_the_one_the_plain_question_reads() {
    let moving = status(
        ProcessState::Running,
        Some(StartupState::Ready),
        Some(TransitionPhase::Loading),
    );
    assert!(moving.is_loading());
    let idle = status(
        ProcessState::Running,
        Some(StartupState::Ready),
        Some(TransitionPhase::Idle),
    );
    assert!(!idle.is_loading());
}
