//! The key table, the dispatcher, and what each key does to the cockpit.

use super::keys::{BINDINGS, Binding, Command, Scope, dispatch};
use super::state::{Cockpit, DebugTab, Effect, Now, Overlay, PickerSort, ToastKind, TuneTab};
use super::state::{SpeedWindow, Toast};
use super::theme::{Mode, Theme};
use crate::tui::{DashboardData, PendingAction};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::time::Instant;

const RUNNING: &str = include_str!("../../../tests/fixtures/tui/running.json");
const IDLE: &str = include_str!("../../../tests/fixtures/tui/idle.json");
const LENT: &str = include_str!("../../../tests/fixtures/tui/lent.json");

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ch(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

fn cockpit(body: &str) -> Cockpit {
    let now = Now::current();
    let mut cockpit = Cockpit::new(Theme::new(Mode::Accent, false), now);
    cockpit.ingest(DashboardData::from_dashboard(body), now);
    cockpit.dirty = false;
    cockpit
}

/// The key a binding names, as a terminal delivers it.
fn event_for(name: &str) -> KeyEvent {
    match name {
        "Enter" => key(KeyCode::Enter),
        "Esc" => key(KeyCode::Esc),
        "Tab" => key(KeyCode::Tab),
        "BackTab" => key(KeyCode::BackTab),
        "Up" => key(KeyCode::Up),
        "Down" => key(KeyCode::Down),
        "Left" => key(KeyCode::Left),
        "Right" => key(KeyCode::Right),
        "PgUp" => key(KeyCode::PageUp),
        "PgDn" => key(KeyCode::PageDown),
        "Home" => key(KeyCode::Home),
        "End" => key(KeyCode::End),
        "Backspace" => key(KeyCode::Backspace),
        single => {
            let mut chars = single.chars();
            let only = chars.next().expect("a key name");
            assert!(chars.next().is_none(), "unknown key name {single}");
            ch(only)
        }
    }
}

#[test]
fn every_binding_dispatches_to_its_own_command() {
    for binding in BINDINGS {
        for name in binding.keys {
            assert_eq!(
                dispatch(binding.scope, event_for(name)),
                Some(binding.command),
                "{:?} {name}",
                binding.scope
            );
        }
        assert!(!binding.help.is_empty());
    }
}

#[test]
fn the_main_esc_row_names_every_message_it_dismisses() {
    // The help screen is this table, and the key behind it (`dismiss_message`) dismisses a
    // standing error *and* a preflight warning: the row has to name both, so that the screen
    // cannot promise less than the key does.
    let esc = BINDINGS
        .iter()
        .find(|binding| binding.scope == Scope::Main && binding.command == Command::Close)
        .expect("the main screen binds Esc to Close");
    assert_eq!(esc.keys, ["Esc"]);
    for word in ["error", "warning"] {
        assert!(esc.help.contains(word), "{word}: {}", esc.help);
    }
}

#[test]
fn comparison_pin_toggles_from_main_and_closes_the_picker_without_model_actions() {
    let mut cockpit = cockpit(RUNNING);
    assert!(!cockpit.comparison_pinned);
    assert_eq!(
        dispatch(Scope::Main, ch('b')),
        Some(Command::ToggleComparison)
    );
    assert_eq!(
        dispatch(Scope::Picker, ch('b')),
        Some(Command::ToggleComparison)
    );
    assert_eq!(cockpit.handle_key(ch('b')), Effect::SaveComparisonPin(true));
    assert!(cockpit.comparison_pinned);
    assert_eq!(cockpit.overlay, Overlay::None);
    assert!(cockpit.dirty);
    cockpit.handle_key(ch('m'));
    assert_eq!(cockpit.overlay, Overlay::Models);
    assert_eq!(
        cockpit.handle_key(ch('b')),
        Effect::SaveComparisonPin(false)
    );
    assert!(!cockpit.comparison_pinned);
    assert_eq!(cockpit.overlay, Overlay::None);
}

#[test]
fn comparison_pin_preserves_filter_and_editor_text_focus_and_tiny_screen_guard() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.handle_key(ch('m'));
    cockpit.handle_key(ch('/'));
    assert_eq!(cockpit.handle_key(ch('b')), Effect::None);
    assert_eq!(cockpit.picker.filter, "b");
    assert_eq!(cockpit.overlay, Overlay::Models);
    assert!(!cockpit.comparison_pinned);
    cockpit.handle_key(key(KeyCode::Esc));
    cockpit.handle_key(key(KeyCode::Esc));
    cockpit.handle_key(ch('s'));
    cockpit.settings.hex_edit = Some(super::state::HexEdit {
        text: "#".to_string(),
        invalid: false,
    });
    assert_eq!(cockpit.handle_key(ch('b')), Effect::None);
    assert_eq!(cockpit.settings.hex_edit.as_ref().unwrap().text, "#b");
    assert!(!cockpit.comparison_pinned);
    cockpit.settings.hex_edit = None;
    cockpit.overlay = Overlay::None;
    cockpit.resize(10, 5);
    assert_eq!(cockpit.handle_key(ch('b')), Effect::None);
    assert!(!cockpit.comparison_pinned);
    cockpit.overlay = Overlay::Models;
    assert_eq!(cockpit.handle_key(ch('b')), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Models);
    for scope in [
        Scope::Tune,
        Scope::Settings,
        Scope::Debug,
        Scope::Help,
        Scope::Confirm,
    ] {
        assert_eq!(dispatch(scope, ch('b')), None, "{scope:?}");
    }
}

#[test]
fn comparison_pin_survives_model_load_and_history_resets_and_resize() {
    let mut cockpit = cockpit(IDLE);
    cockpit.handle_key(ch('b'));
    for body in [super::app_tests::LOADING, RUNNING, IDLE, RUNNING] {
        cockpit.ingest(DashboardData::from_dashboard(body), Now::current());
        cockpit.resize(200, 60);
        cockpit.resize(60, 15);
        assert!(cockpit.comparison_pinned);
    }
}

#[test]
fn no_key_is_bound_twice_in_a_scope() {
    let rows: Vec<&Binding> = BINDINGS.iter().collect();
    for (index, first) in rows.iter().enumerate() {
        for second in &rows[index + 1..] {
            if first.scope != second.scope {
                continue;
            }
            for name in first.keys {
                assert!(
                    !second.keys.contains(name),
                    "{:?}: {name} means {:?} and {:?}",
                    first.scope,
                    first.command,
                    second.command
                );
            }
        }
    }
}

#[test]
fn the_table_has_every_row_of_the_spec() {
    let has = |scope, command| {
        BINDINGS
            .iter()
            .any(|b| b.scope == scope && b.command == command)
    };
    for command in [
        Command::OpenModels,
        Command::Load,
        Command::Stop,
        Command::Restart,
        Command::Fallback,
        Command::TakeBackGpu,
        Command::OpenTune,
        Command::OpenSettings,
        Command::OpenPrice,
        Command::OpenDebug,
        Command::CycleWindow,
        Command::OpenHelp,
        Command::Close,
        Command::Quit,
    ] {
        assert!(has(Scope::Main, command), "{command:?}");
    }
    for scope in [Scope::Picker, Scope::Tune, Scope::Debug, Scope::Help] {
        for command in [
            Command::Up,
            Command::Down,
            Command::PageUp,
            Command::PageDown,
            Command::Top,
            Command::Bottom,
            Command::Close,
        ] {
            assert!(has(scope, command), "{scope:?} {command:?}");
        }
    }
    for command in [Command::NextTab, Command::PrevTab] {
        assert!(has(Scope::Tune, command) && has(Scope::Debug, command));
    }
    for n in 1..=4 {
        assert!(has(Scope::Tune, Command::Mode(n)));
    }
    // The owner's price field, and the logs tab's stream switch.
    assert!(has(Scope::Tune, Command::EditPrice));
    assert!(has(Scope::Debug, Command::NextStream));
    for command in [
        Command::Filter,
        Command::Sort,
        Command::ShowAll,
        Command::Load,
    ] {
        assert!(has(Scope::Picker, command), "{command:?}");
    }
    assert!(has(Scope::Confirm, Command::Yes) && has(Scope::Confirm, Command::No));
}

#[test]
fn control_and_alt_chords_are_never_commands() {
    for modifier in [
        KeyModifiers::CONTROL,
        KeyModifiers::ALT,
        KeyModifiers::SUPER,
    ] {
        for name in ["q", "m", "S", "Esc", "Enter", "?"] {
            let mut event = event_for(name);
            event.modifiers = modifier;
            assert_eq!(dispatch(Scope::Main, event), None, "{modifier:?} {name}");
        }
    }
    // Shift is how some terminals deliver an uppercase letter.
    let mut shifted = ch('S');
    shifted.modifiers = KeyModifiers::SHIFT;
    assert_eq!(dispatch(Scope::Main, shifted), Some(Command::Stop));
}

#[test]
fn m_and_question_mark_work_everywhere_but_in_a_confirmation() {
    for scope in [Scope::Main, Scope::Picker, Scope::Tune, Scope::Debug] {
        assert_eq!(
            dispatch(scope, ch('m')),
            Some(Command::OpenModels),
            "{scope:?}"
        );
        assert_eq!(
            dispatch(scope, ch('?')),
            Some(Command::OpenHelp),
            "{scope:?}"
        );
    }
    assert_eq!(dispatch(Scope::Confirm, ch('m')), None);
    assert_eq!(dispatch(Scope::Confirm, ch('?')), None);
    // Nothing else on the main screen leaks into a pop-up.
    assert_eq!(dispatch(Scope::Tune, ch('S')), None);
    assert_eq!(dispatch(Scope::Debug, ch('t')), None);
}

#[test]
fn q_quits_only_on_the_main_screen() {
    assert_eq!(dispatch(Scope::Main, ch('q')), Some(Command::Quit));
    for scope in [
        Scope::Picker,
        Scope::Tune,
        Scope::Debug,
        Scope::Help,
        Scope::Confirm,
    ] {
        assert_eq!(dispatch(scope, ch('q')), None, "{scope:?}");
    }
}

#[test]
fn g_takes_the_gpu_back_on_main_and_jumps_to_the_end_in_a_pop_up() {
    assert_eq!(dispatch(Scope::Main, ch('G')), Some(Command::TakeBackGpu));
    assert_eq!(dispatch(Scope::Debug, ch('G')), Some(Command::Bottom));
    assert_eq!(dispatch(Scope::Picker, ch('G')), Some(Command::Bottom));
}

// ---- what a key does to the cockpit -----------------------------------------------------------

#[test]
fn escape_on_main_does_nothing_and_q_quits() {
    let mut cockpit = cockpit(RUNNING);
    assert_eq!(cockpit.handle_key(key(KeyCode::Esc)), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::None);
    assert!(!cockpit.dirty, "Esc changed nothing, so nothing is redrawn");
    assert_eq!(cockpit.handle_key(ch('q')), Effect::Quit);
}

#[test]
fn escape_dismisses_an_error_toast_and_only_that() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.toast = Some(Toast {
        text: "✕ restart: HTTP 409".into(),
        kind: ToastKind::Error,
        expires: None,
    });
    assert_eq!(cockpit.handle_key(key(KeyCode::Esc)), Effect::None);
    assert_eq!(cockpit.toast, None);
    assert!(cockpit.dirty);

    // A success message is not dismissed by Esc: it clears itself.
    let expires = Some(Instant::now());
    cockpit.toast = Some(Toast {
        text: "✓ restart".into(),
        kind: ToastKind::Success,
        expires,
    });
    cockpit.dirty = false;
    cockpit.handle_key(key(KeyCode::Esc));
    assert!(cockpit.toast.is_some());
    assert!(!cockpit.dirty);
}

#[test]
fn lowercase_keys_open_views() {
    for (letter, expected) in [
        ('m', Overlay::Models),
        ('t', Overlay::Tune(TuneTab::Modes)),
        ('d', Overlay::Debug(DebugTab::Events)),
        ('?', Overlay::Help),
    ] {
        let mut cockpit = cockpit(RUNNING);
        assert_eq!(cockpit.handle_key(ch(letter)), Effect::None);
        assert_eq!(cockpit.overlay, expected, "{letter}");
        assert!(cockpit.dirty);
        // Esc closes a pop-up (and `?` closes help).
        assert_eq!(cockpit.handle_key(key(KeyCode::Esc)), Effect::None);
        assert_eq!(cockpit.overlay, Overlay::None, "{letter}");
    }
    let mut cockpit = cockpit(RUNNING);
    cockpit.handle_key(ch('?'));
    cockpit.handle_key(ch('?'));
    assert_eq!(cockpit.overlay, Overlay::None);
}

#[test]
fn w_cycles_the_speed_window_from_ten_minutes() {
    let mut cockpit = cockpit(RUNNING);
    assert_eq!(cockpit.window, SpeedWindow::TenMin);
    cockpit.handle_key(ch('w'));
    assert_eq!(cockpit.window, SpeedWindow::OneHour);
    cockpit.handle_key(ch('w'));
    assert_eq!(cockpit.window, SpeedWindow::OneMin);
    cockpit.handle_key(ch('w'));
    assert_eq!(cockpit.window, SpeedWindow::TenMin);
}

#[test]
fn uppercase_actions_open_confirm() {
    for (letter, action) in [
        ('S', PendingAction::Stop),
        ('R', PendingAction::Restart),
        ('F', PendingAction::Fallback),
    ] {
        let mut cockpit = cockpit(RUNNING);
        assert_eq!(cockpit.handle_key(ch(letter)), Effect::None, "{letter}");
        assert_eq!(cockpit.overlay, Overlay::Confirm(action), "{letter}");
        assert!(cockpit.dirty);
    }
}

#[test]
fn g_opens_a_confirmation_only_while_the_gpu_is_lent() {
    let mut running = cockpit(RUNNING);
    assert_eq!(running.handle_key(ch('G')), Effect::None);
    assert_eq!(running.overlay, Overlay::None);
    assert!(!running.dirty);

    let mut lent = cockpit(LENT);
    assert_eq!(lent.handle_key(ch('G')), Effect::None);
    assert_eq!(lent.overlay, Overlay::Confirm(PendingAction::LeaseRevoke));
}

#[test]
fn a_confirmation_runs_on_y_or_enter_and_cancels_on_n_or_escape() {
    for accept in [ch('y'), key(KeyCode::Enter)] {
        let mut cockpit = cockpit(RUNNING);
        cockpit.handle_key(ch('R'));
        assert_eq!(
            cockpit.handle_key(accept),
            Effect::Start(PendingAction::Restart)
        );
        assert_eq!(cockpit.overlay, Overlay::None);
    }
    for cancel in [ch('n'), key(KeyCode::Esc)] {
        let mut cockpit = cockpit(RUNNING);
        cockpit.handle_key(ch('R'));
        assert_eq!(cockpit.handle_key(cancel), Effect::None);
        assert_eq!(cockpit.overlay, Overlay::None);
    }
    // Other keys leave the question open, and nothing else acts behind it.
    let mut cockpit = cockpit(RUNNING);
    cockpit.handle_key(ch('S'));
    for other in [ch('q'), ch('S'), ch('m'), ch('x')] {
        assert_eq!(cockpit.handle_key(other), Effect::None);
        assert_eq!(cockpit.overlay, Overlay::Confirm(PendingAction::Stop));
    }
}

#[test]
fn enter_loads_the_last_model_only_while_idle() {
    let mut idle = cockpit(IDLE);
    let last = idle.vm.last_model.clone().expect("a model on disk").key;
    assert_eq!(
        idle.handle_key(key(KeyCode::Enter)),
        Effect::Start(PendingAction::Switch { model: last })
    );
    let mut running = cockpit(RUNNING);
    assert_eq!(running.handle_key(key(KeyCode::Enter)), Effect::None);
    assert_eq!(running.overlay, Overlay::None);
}

#[test]
fn tabs_cycle_in_the_tune_and_debug_pop_ups() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.handle_key(ch('t'));
    cockpit.handle_key(key(KeyCode::Tab));
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
    cockpit.handle_key(key(KeyCode::Left));
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Modes));

    cockpit.handle_key(key(KeyCode::Esc));
    cockpit.handle_key(ch('d'));
    let mut seen = Vec::new();
    for _ in 0..3 {
        cockpit.handle_key(key(KeyCode::Tab));
        seen.push(cockpit.overlay.clone());
    }
    assert_eq!(
        seen,
        [
            Overlay::Debug(DebugTab::Logs),
            Overlay::Debug(DebugTab::Calls),
            Overlay::Debug(DebugTab::Events)
        ]
    );
    cockpit.handle_key(key(KeyCode::BackTab));
    assert_eq!(cockpit.overlay, Overlay::Debug(DebugTab::Calls));
}

#[test]
fn the_picker_selects_filters_sorts_and_shows_all() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.handle_key(ch('m'));
    let listed = cockpit.vm.models.len();
    assert!(listed >= 2, "the fixture lists several models");
    cockpit.handle_key(key(KeyCode::Down));
    assert_eq!(cockpit.picker.selected, 1);
    cockpit.handle_key(ch('j'));
    assert_eq!(cockpit.picker.selected, 2.min(listed - 1));
    cockpit.handle_key(ch('G'));
    assert_eq!(cockpit.picker.selected, listed - 1);
    cockpit.handle_key(ch('k'));
    assert_eq!(cockpit.picker.selected, listed - 2);
    cockpit.handle_key(ch('g'));
    assert_eq!(cockpit.picker.selected, 0);
    cockpit.handle_key(key(KeyCode::Up));
    assert_eq!(cockpit.picker.selected, 0);

    cockpit.handle_key(ch('o'));
    assert_eq!(cockpit.picker.sort, PickerSort::Decode);
    for _ in 0..3 {
        cockpit.handle_key(ch('o'));
    }
    assert_eq!(cockpit.picker.sort, PickerSort::Name);

    let all = cockpit.vm.all_models.len();
    cockpit.handle_key(ch('a'));
    assert!(cockpit.picker.show_all);
    cockpit.handle_key(ch('G'));
    assert_eq!(cockpit.picker.selected, all - 1);
    cockpit.handle_key(ch('a'));
    assert!(!cockpit.picker.show_all);
    assert_eq!(
        cockpit.picker.selected,
        listed - 1,
        "the selection stays on a row"
    );

    // `/` types a filter; Backspace edits, Enter keeps it, Esc drops it.
    cockpit.handle_key(ch('/'));
    assert!(cockpit.picker.filtering);
    for letter in "qwq".chars() {
        cockpit.handle_key(ch(letter));
    }
    cockpit.handle_key(key(KeyCode::Backspace));
    assert_eq!(cockpit.picker.filter, "qw");
    assert_eq!(
        cockpit.overlay,
        Overlay::Models,
        "letters are text, not keys"
    );
    // A chord is not text.
    cockpit.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert_eq!(cockpit.picker.filter, "qw");
    cockpit.handle_key(key(KeyCode::Enter));
    assert!(!cockpit.picker.filtering);
    assert_eq!(cockpit.picker.filter, "qw");
    cockpit.handle_key(ch('/'));
    cockpit.handle_key(key(KeyCode::Esc));
    assert!(!cockpit.picker.filtering);
    assert_eq!(cockpit.picker.filter, "");
    assert_eq!(cockpit.overlay, Overlay::Models);
}

#[test]
fn only_key_presses_are_handled_and_a_resize_marks_the_screen_stale() {
    let mut cockpit = cockpit(RUNNING);
    let mut release = key(KeyCode::Char('q'));
    release.kind = KeyEventKind::Release;
    assert_eq!(cockpit.handle_event(&Event::Key(release)), Effect::None);
    let mut repeat = key(KeyCode::Char('t'));
    repeat.kind = KeyEventKind::Repeat;
    assert_eq!(cockpit.handle_event(&Event::Key(repeat)), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::None);
    assert!(!cockpit.dirty);

    assert_eq!(
        cockpit.handle_event(&Event::Key(key(KeyCode::Char('q')))),
        Effect::Quit
    );
    assert_eq!(cockpit.handle_event(&Event::Resize(100, 40)), Effect::None);
    assert!(cockpit.dirty);
    cockpit.dirty = false;
    assert_eq!(cockpit.handle_event(&Event::FocusGained), Effect::None);
    assert!(!cockpit.dirty);
}

#[test]
fn help_scrolls_within_its_text() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.handle_key(ch('?'));
    cockpit.handle_key(key(KeyCode::Up));
    assert_eq!(cockpit.help_scroll, 0);
    cockpit.handle_key(key(KeyCode::Down));
    cockpit.handle_key(ch('j'));
    assert_eq!(cockpit.help_scroll, 2);
    cockpit.handle_key(ch('G'));
    let last = cockpit.help_scroll;
    assert!(last > 10);
    cockpit.handle_key(key(KeyCode::PageDown));
    assert_eq!(cockpit.help_scroll, last, "no scrolling past the end");
    cockpit.handle_key(ch('g'));
    assert_eq!(cockpit.help_scroll, 0);
    // Opening help again starts at the top.
    cockpit.handle_key(key(KeyCode::PageDown));
    cockpit.handle_key(key(KeyCode::Esc));
    cockpit.handle_key(ch('?'));
    assert_eq!(cockpit.help_scroll, 0);
}

#[test]
fn the_idle_list_keys_are_main_screen_keys_and_capital_g_stays_the_gpu_key() {
    for (name, command) in [
        ("Up", Command::Up),
        ("k", Command::Up),
        ("Down", Command::Down),
        ("j", Command::Down),
        ("PgUp", Command::PageUp),
        ("PgDn", Command::PageDown),
        ("g", Command::Top),
        ("Home", Command::Top),
        ("End", Command::Bottom),
    ] {
        assert_eq!(
            dispatch(Scope::Main, event_for(name)),
            Some(command),
            "{name}"
        );
    }
    // G takes the GPU back on the main screen; the list's last row is End.
    assert_eq!(dispatch(Scope::Main, ch('G')), Some(Command::TakeBackGpu));
}

#[test]
fn the_list_keys_do_nothing_on_the_main_screen_unless_the_daemon_is_idle() {
    for body in [RUNNING, LENT] {
        let mut cockpit = cockpit(body);
        for name in ["Up", "k", "Down", "j", "PgUp", "PgDn", "g", "Home", "End"] {
            assert_eq!(cockpit.handle_key(event_for(name)), Effect::None, "{name}");
        }
        assert!(cockpit.picker.choice.is_none());
        assert_eq!(cockpit.overlay, Overlay::None);
    }
    // Idle: they move the arrow (and only that).
    let mut idle = cockpit(IDLE);
    assert_eq!(idle.handle_key(ch('j')), Effect::None);
    assert!(idle.picker.choice.is_some());
    assert_eq!(idle.overlay, Overlay::None);
}
