//! The window that comes and goes: the gate that orders a show, a hide and the toolkit's word that
//! a window is gone (pure, no toolkit), and the frame on the mock runtime, which builds the window
//! from the entry of `tauri.conf.json` and never builds a second.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use tauri::test::{MockRuntime, mock_builder};
use tauri::{Manager, WebviewUrl};

use crate::MAIN_WINDOW;
use crate::door_fixture_tests::{Asked, BoardLog, DoorLog, not_waits_for, waits_for};
use crate::shell::Shell;
use crate::webview::{Forward, Frame, Gate, Show, bring_forward, page_for};
use crate::window::Lifecycle;

/// What a window was asked, in order.
#[derive(Default)]
struct Recorded(std::cell::RefCell<Vec<&'static str>>);

impl Forward for Recorded {
    fn unminimize(&self) {
        self.0.borrow_mut().push("unminimize");
    }
    fn show(&self) {
        self.0.borrow_mut().push("show");
    }
    fn set_focus(&self) {
        self.0.borrow_mut().push("set_focus");
    }
}

/// WIN-216: a second start of the app brings a minimized window back: it is restored before it
/// is shown and focused, not only shown and focused in the task bar.
#[test]
fn bringing_the_window_forward_restores_a_minimized_one_first() {
    let window = Recorded::default();
    bring_forward(&window);
    assert_eq!(*window.0.borrow(), ["unminimize", "show", "set_focus"]);
}

#[test]
fn a_show_reveals_a_window_that_is_there_and_builds_one_that_is_not() {
    let gate = Gate::default();
    assert_eq!(gate.show(true), Show::Reveal);
    assert_eq!(gate.show(false), Show::Build);
}

#[test]
fn a_show_that_comes_while_the_window_is_closing_waits_for_the_toolkit() {
    let gate = Gate::default();
    assert!(gate.hide(true), "the window exists and is destroyed");
    assert!(!gate.hide(true), "a second hide does not destroy it twice");
    assert!(
        !gate.present(true),
        "a window on its way out is not a window a show would reveal"
    );

    assert_eq!(
        gate.show(true),
        Show::Later,
        "a label cannot be built twice"
    );
    assert_eq!(
        gate.show(true),
        Show::Later,
        "and a second show waits as well"
    );
    assert!(
        gate.destroyed(),
        "the toolkit says it is gone: the show that waited is carried out"
    );
    assert!(!gate.destroyed(), "and only once");
    assert_eq!(gate.show(false), Show::Build);
}

#[test]
fn a_window_that_closes_with_nobody_waiting_is_not_built_again() {
    let gate = Gate::default();
    assert!(gate.hide(true));
    assert!(!gate.destroyed(), "nobody asked for the window");
    assert!(!gate.present(false));
}

#[test]
fn a_hide_with_no_window_destroys_nothing() {
    let gate = Gate::default();
    assert!(!gate.hide(false));
    assert_eq!(
        gate.show(false),
        Show::Build,
        "and leaves the next show alone"
    );
}

#[test]
fn a_destroy_the_toolkit_refused_leaves_the_window_open_to_a_show() {
    let gate = Gate::default();
    assert!(gate.hide(true));
    gate.hide_failed();
    assert_eq!(gate.show(true), Show::Reveal);
    assert!(!gate.destroyed(), "no show waited");
}

#[test]
fn a_close_that_follows_a_show_that_waited_takes_the_show_back() {
    let gate = Gate::default();
    assert!(gate.hide(true));
    assert_eq!(
        gate.show(true),
        Show::Later,
        "a show inside the destroy gap"
    );

    assert!(
        !gate.hide(true),
        "a second close destroys nothing: the window is closing already"
    );

    assert!(
        !gate.destroyed(),
        "the last request was a close: the window does not come back"
    );
}

#[test]
fn a_closing_window_the_toolkit_no_longer_has_is_a_missed_word_and_the_next_show_builds() {
    let gate = Gate::default();
    assert!(gate.hide(true));

    assert_eq!(
        gate.show(false),
        Show::Build,
        "nothing is left to wait for; the tray's \"Open window\" must not be dead for good"
    );
    assert!(
        !gate.destroyed(),
        "and the late word of that destroy, if it ever comes, builds no second window"
    );
    assert_eq!(gate.show(true), Show::Reveal, "the gate is open again");
}

#[test]
fn the_size_of_the_window_that_closed_comes_back_and_nothing_else_does() {
    let gate = Gate::default();
    assert_eq!(
        gate.size(),
        None,
        "a first window has the size of the entry"
    );
    gate.remember_size(1000.0, 640.5);
    assert_eq!(gate.size(), Some((1000.0, 640.5)));
    gate.remember_size(f64::NAN, 640.0);
    assert_eq!(gate.size(), None, "a length that is not a size is not kept");
    gate.remember_size(0.0, 0.0);
    assert_eq!(gate.size(), None);
}

#[test]
fn the_page_is_the_start_page_with_the_route_as_its_fragment() {
    assert_eq!(page_for(None), PathBuf::from("index.html"));
    assert_eq!(
        page_for(Some("/models/aster-35b")),
        PathBuf::from("index.html#/models/aster-35b")
    );
}

/// A mock app with no window (the entry of `tauri.conf.json` says `create: false`), a frame over
/// it, its gate, and what the shell's window door was asked.
fn frame_of_an_empty_app() -> (
    tauri::App<MockRuntime>,
    Frame<MockRuntime>,
    Arc<Gate>,
    Receiver<Asked>,
) {
    let app = mock_builder()
        .build(tauri::generate_context!())
        .expect("the mock app builds on the shell's own context");
    let (door, asked) = DoorLog::new("main");
    let shell = Shell::new(
        door,
        Arc::new(BoardLog::default()),
        Arc::new(Lifecycle::default()),
        None,
    );
    let gate = Arc::new(Gate::default());
    let frame = Frame::new(
        app.handle().clone(),
        Arc::downgrade(&shell),
        Arc::clone(&gate),
    );
    // the shell lives as long as the app does in these tests
    app.manage(shell);
    (app, frame, gate, asked)
}

#[test]
fn the_app_starts_with_no_window_and_a_show_builds_the_one_of_the_entry() {
    let (app, frame, _gate, _asked) = frame_of_an_empty_app();
    assert!(
        app.get_webview_window(MAIN_WINDOW).is_none(),
        "the entry says create: false, so a tray-only run holds no webview"
    );

    frame.show();

    let window = app
        .get_webview_window(MAIN_WINDOW)
        .expect("a show builds the main window");
    assert_eq!(window.label(), MAIN_WINDOW);
    frame.show();
    assert_eq!(
        app.webview_windows().len(),
        1,
        "a second show reveals the window and builds no second"
    );
}

#[test]
fn a_hide_starts_the_destroy_and_the_gate_holds_a_show_until_it_is_done() {
    let (app, frame, gate, _asked) = frame_of_an_empty_app();
    frame.show();
    assert!(gate.present(app.get_webview_window(MAIN_WINDOW).is_some()));

    frame.hide();

    assert!(
        !gate.present(true),
        "a window that is closing is no window to reveal"
    );
    assert_eq!(gate.show(true), Show::Later);
    frame.hide(); // a second hide while it closes does nothing and does not fail
}

#[test]
fn a_show_that_waited_is_built_when_the_toolkit_says_the_window_is_gone_and_is_noted_on_screen() {
    let (app, frame, gate, asked) = frame_of_an_empty_app();
    // A window is closing and a show waits for it: the gate's own steps. The mock runtime never
    // sends the word that a window is destroyed, so the test sends it by hand, at the point where
    // the toolkit has already dropped the label.
    assert!(gate.hide(true));
    assert_eq!(gate.show(true), Show::Later);
    assert!(app.get_webview_window(MAIN_WINDOW).is_none());

    frame.destroyed();

    assert!(
        app.get_webview_window(MAIN_WINDOW).is_some(),
        "the show that waited is carried out"
    );
    assert!(
        waits_for(&asked, |fact| matches!(
            fact,
            Asked::Noted { visible: true, .. }
        )),
        "the destroy told the core that nothing is on screen; the window that was built after it \
         is, and the core is told"
    );
}

#[test]
fn a_window_that_closes_with_nobody_waiting_is_not_built_and_the_shell_hears_nothing() {
    let (app, frame, gate, asked) = frame_of_an_empty_app();
    assert!(gate.hide(true));

    frame.destroyed();

    assert!(app.get_webview_window(MAIN_WINDOW).is_none());
    assert!(
        not_waits_for(&asked, |fact| matches!(fact, Asked::Noted { .. })),
        "a window that stays closed is the hidden state, which the close already noted"
    );
}

#[test]
fn a_window_is_built_on_the_page_and_at_the_size_of_the_last() {
    let (_app, frame, gate, _asked) = frame_of_an_empty_app();
    let entry = frame
        .window_config(None)
        .expect("the entry of tauri.conf.json");
    assert_eq!(entry.url, WebviewUrl::App(PathBuf::from("index.html")));
    let (entry_width, entry_height) = (entry.width, entry.height);

    gate.remember_size(1000.0, 640.5);
    let config = frame
        .window_config(Some("/models/aster-35b"))
        .expect("the entry of tauri.conf.json");

    assert_eq!(
        config.url,
        WebviewUrl::App(PathBuf::from("index.html#/models/aster-35b")),
        "a reopened window lands on the page the last one closed on, not on the start page"
    );
    assert_eq!(
        (config.width, config.height),
        (1000.0, 640.5),
        "and at the size it closed with"
    );
    assert!(
        (entry_width, entry_height) != (1000.0, 640.5),
        "the entry's own size is what a first window has"
    );

    let window = frame
        .create(Some("/models/aster-35b"))
        .expect("the window is built");
    assert_eq!(
        window.url().expect("the address").fragment(),
        Some("/models/aster-35b"),
        "the window that is made is the one the config describes"
    );
}

/// A cold WebView2 showed a white page for a moment before the dark theme stood. The window
/// is shown on the page's own ground: the chosen theme's, or the desktop's for "system".
#[test]
fn the_window_is_shown_on_the_ground_of_the_theme_it_will_draw() {
    use crate::webview::ground_of;
    use inference_brain::desktop::prefs::Theme;
    use tauri::window::Color;
    let dark = Color(0x08, 0x09, 0x0A, 0xFF);
    let light = Color(0xF1, 0xF1, 0xF3, 0xFF);
    assert_eq!(ground_of(Theme::Dark, false), dark);
    assert_eq!(ground_of(Theme::Light, true), light);
    assert_eq!(ground_of(Theme::System, true), dark);
    assert_eq!(ground_of(Theme::System, false), light);
    // The page's tokens are the same colours, so the first frame of the page changes nothing.
    let tokens = include_str!("../../ui/src/styles/tokens.css");
    assert!(tokens.contains("--ib-ground: #08090A;") && tokens.contains("--ib-ground: #F1F1F3;"));
}
