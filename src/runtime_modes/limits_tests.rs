//! The row form and the reasoning budget are two independent switches of a profile row.
//! The shipped tables use three of the four combinations; these tests build each combination
//! so that changing how one switch is read cannot silently move the other.
use super::*;

const SAMPLERS: (&str, &str, &str) = ("0.5", "0.9", "0.0");

fn row(history: History, reasoning: Reasoning, effort: Option<&'static str>) -> ModeProfile {
    ModeProfile {
        name: ModeName::Coding,
        label: ModeName::Coding,
        reasoning,
        effort,
        temperature: SAMPLERS.0,
        top_p: SAMPLERS.1,
        presence_penalty: SAMPLERS.2,
        history,
    }
}

fn launch(history: History, reasoning: Reasoning, preserve: Option<bool>) -> ModeLaunch {
    let profile = row(history, reasoning, Some("low"));
    mode_launch(&[Mode::built_in(&profile)], "coding", preserve).unwrap()
}

fn has_budget(launch: &ModeLaunch) -> bool {
    launch.args.iter().any(|arg| arg == "--reasoning-budget")
}

fn has_history_flag(launch: &ModeLaunch) -> bool {
    preserve_thinking_from_args(&launch.args).is_some()
}

#[test]
fn a_fixed_history_row_ignores_the_request_and_closes_with_a_budget() {
    for (history, kept) in [(History::Keep, true), (History::Drop, false)] {
        for reasoning in [Reasoning::On, Reasoning::Off] {
            for preserve in [None, Some(true), Some(false)] {
                let launch = launch(history, reasoning, preserve);
                assert_eq!(launch.preserve_thinking, None);
                assert!(!has_history_flag(&launch));
                assert!(has_budget(&launch));
                assert!(launch.args.contains(&format!(
                    "{{\"preserve_thinking\":{kept},\"reasoning_effort\":\"low\"}}"
                )));
            }
        }
    }
}

#[test]
fn a_request_row_takes_the_history_from_the_request_and_has_no_budget() {
    for reasoning in [Reasoning::On, Reasoning::Off] {
        for (preserve, expected) in [(None, true), (Some(true), true), (Some(false), false)] {
            let launch = launch(History::FromRequest, reasoning, preserve);
            assert_eq!(launch.preserve_thinking, Some(expected));
            assert_eq!(preserve_thinking_from_args(&launch.args), Some(expected));
            assert!(!has_budget(&launch));
        }
    }
}

#[test]
fn the_budget_follows_the_reasoning_of_a_fixed_history_row() {
    let reasoning_on = launch(History::Keep, Reasoning::On, None);
    let tail = &reasoning_on.args[reasoning_on.args.len() - 4..];
    assert_eq!(
        tail,
        [
            "--reasoning-budget",
            DEFAULT_REASONING_BUDGET,
            "--reasoning-budget-message",
            DEFAULT_REASONING_BUDGET_MESSAGE,
        ]
    );
    let reasoning_off = launch(History::Drop, Reasoning::Off, None);
    let tail = &reasoning_off.args[reasoning_off.args.len() - 2..];
    assert_eq!(tail, ["--reasoning-budget", "0"]);
}

#[test]
fn reasoning_spells_the_value_the_server_receives() {
    assert_eq!(Reasoning::On.as_str(), "on");
    assert_eq!(Reasoning::Off.as_str(), "off");
    let launch = launch(History::Keep, Reasoning::Off, None);
    assert_eq!(&launch.args[..2], ["--reasoning", "off"]);
}
