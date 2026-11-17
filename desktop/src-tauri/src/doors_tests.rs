//! The production door to the window, on the mock runtime: an event goes out on the channel it
//! names, with the payload it carries, and on no other. (The notification and the clipboard doors
//! talk to the owner's desktop and are not run here.)

use std::sync::Arc;
use std::sync::mpsc::channel;

use serde_json::{Value, json};
use tauri::Listener;
use tauri::test::{MockRuntime, mock_builder};

use inference_brain::desktop::events::{ConnectionState, Notice, WindowState};
use inference_brain::desktop::{DesktopEvent, Listing};

use crate::QUIT_PROGRESS;
use crate::door_fixture_tests::{BoardLog, DoorLog, PATIENCE};
use crate::doors::WindowDoor;
use crate::shell::forward;
use crate::window::{Door, Lifecycle};

fn every_channel() -> Vec<&'static str> {
    let mut channels = DesktopEvent::CHANNELS.to_vec();
    channels.push(QUIT_PROGRESS);
    channels
}

/// A receiver per channel, hearing what is emitted on it.
type Heard = Vec<(&'static str, std::sync::mpsc::Receiver<Value>)>;

/// The door of a mock app, and a receiver per channel that hears what is emitted on it.
fn door_with_listeners() -> (tauri::App<MockRuntime>, WindowDoor<MockRuntime>, Heard) {
    let app = mock_builder()
        .build(tauri::generate_context!())
        .expect("the mock app builds on the shell's own context");
    let door = WindowDoor::<MockRuntime>::new(Arc::new(Lifecycle::default()));
    let (shell_door, _asked) = DoorLog::new("main");
    let shell = crate::shell::Shell::new(
        shell_door,
        Arc::new(BoardLog::default()),
        Arc::new(Lifecycle::default()),
        None,
    );
    door.arm(&shell, app.handle());
    let heard = every_channel()
        .into_iter()
        .map(|channel| {
            let (said, heard) = channel_pair();
            app.listen_any(channel, move |event| {
                let payload = serde_json::from_str(event.payload()).unwrap_or(Value::Null);
                let _ = said.send(payload);
            });
            (channel, heard)
        })
        .collect();
    (app, door, heard)
}

fn channel_pair() -> (
    std::sync::mpsc::Sender<Value>,
    std::sync::mpsc::Receiver<Value>,
) {
    channel()
}

#[test]
fn an_event_goes_out_on_its_own_channel_and_on_no_other() {
    let (_app, door, heard) = door_with_listeners();
    let events = [
        DesktopEvent::Connection(ConnectionState::Lost),
        DesktopEvent::Window(WindowState {
            visible: false,
            focused: false,
        }),
        DesktopEvent::Notice(Notice::TokenRegenerated),
    ];

    for event in &events {
        forward(&door, event, Listing::Whole);
    }

    for event in &events {
        let channel = event.channel();
        let (_, receiver) = heard
            .iter()
            .find(|(name, _)| *name == channel)
            .expect("a listener per channel");
        let payload = receiver.recv_timeout(PATIENCE).expect("the event arrived");
        assert_eq!(
            payload,
            event.payload().expect("a payload"),
            "{channel} carries the bare payload of its event"
        );
    }
    for (channel, receiver) in &heard {
        assert!(
            receiver.try_recv().is_err(),
            "{channel} heard an event that belongs to another channel"
        );
    }
}

#[test]
fn the_seconds_of_a_stop_go_out_on_the_shells_own_channel() {
    let (_app, door, heard) = door_with_listeners();

    door.emit_quit_progress(7, true);

    let (_, receiver) = heard
        .iter()
        .find(|(name, _)| *name == QUIT_PROGRESS)
        .expect("a listener for the countdown");
    assert_eq!(
        receiver.recv_timeout(PATIENCE).expect("the count arrived"),
        json!({ "elapsed_s": 7, "saves_state": true })
    );
    for (channel, other) in heard.iter().filter(|(name, _)| *name != QUIT_PROGRESS) {
        assert!(other.try_recv().is_err(), "{channel} heard the countdown");
    }
}
