//! Doors that record, for the tests of the shell's decisions: a window that answers what the test
//! says and writes down what it was asked, a clipboard and a tray that do the same.
//!
//! Every fact goes through a channel, so every read has its own deadline and a broken test fails in
//! seconds instead of hanging.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use inference_brain::desktop::tray::TrayState;
use inference_brain::desktop::{DesktopError, SecretSink, WindowState};
use serde_json::Value;

use crate::clipboard::TokenClipboard;
use crate::commands::ShellError;
use crate::text::Lang;
use crate::tray::TrayView;
use crate::window::{Door, Lifecycle};

/// How long a test waits for one fact: a ceiling, not a delay (style rule 15).
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);
/// The pace a test ticks at: the shell's real pace is one second, a test's is milliseconds.
pub(crate) const TICK: Duration = Duration::from_millis(20);

/// One thing the shell asked of the window.
#[derive(Clone, Debug)]
pub(crate) enum Asked {
    /// The page was told that the window is minimised, or back.
    Rest {
        minimised: bool,
    },
    Show {
        on: ThreadId,
    },
    Hide,
    Zoom {
        factor: f64,
    },
    Destroyed,
    Exit,
    Noted {
        visible: bool,
        focused: bool,
    },
    QuitProgress {
        elapsed_s: u64,
        saves_state: bool,
    },
    Notified {
        title: String,
        body: String,
    },
    Emitted {
        channel: String,
        payload: Value,
    },
}

/// A window that records.
pub(crate) struct DoorLog {
    asked: Sender<Asked>,
    main: &'static str,
    pub(crate) lifecycle: Arc<Lifecycle>,
    pub(crate) focused: AtomicBool,
    visible: AtomicBool,
    /// Whether a window exists: none at the start, as in production; a show builds one and a hide
    /// destroys it.
    window: AtomicBool,
}

impl DoorLog {
    pub(crate) fn new(main: &'static str) -> (Arc<Self>, Receiver<Asked>) {
        let (asked, seen) = channel();
        let door = Arc::new(Self {
            asked,
            main,
            lifecycle: Arc::new(Lifecycle::default()),
            focused: AtomicBool::new(true),
            visible: AtomicBool::new(true),
            window: AtomicBool::new(false),
        });
        (door, seen)
    }

    /// A window that is already open, as one a person is looking at: the door is not asked to show
    /// it, so the record holds only what the test provokes.
    pub(crate) fn with_open_window(self: Arc<Self>) -> Arc<Self> {
        self.window.store(true, Ordering::SeqCst);
        self
    }
}

impl Door for DoorLog {
    fn main_label(&self) -> &'static str {
        self.main
    }

    fn language(&self) -> Lang {
        Lang::En
    }

    fn show_main(&self) {
        self.visible.store(true, Ordering::SeqCst);
        self.window.store(true, Ordering::SeqCst);
        let _ = self.asked.send(Asked::Show {
            on: thread::current().id(),
        });
    }

    fn hide_main(&self) {
        self.visible.store(false, Ordering::SeqCst);
        self.window.store(false, Ordering::SeqCst);
        let _ = self.asked.send(Asked::Hide);
    }

    fn zoom(&self, factor: f64) {
        let _ = self.asked.send(Asked::Zoom { factor });
    }

    fn has_window(&self) -> bool {
        self.window.load(Ordering::SeqCst)
    }

    fn window_destroyed(&self) {
        let _ = self.asked.send(Asked::Destroyed);
    }

    fn rest(&self, minimised: bool) {
        self.visible.store(!minimised, Ordering::SeqCst);
        let _ = self.asked.send(Asked::Rest { minimised });
    }

    fn is_visible(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }

    fn is_focused(&self) -> bool {
        self.focused.load(Ordering::SeqCst)
    }

    fn note_window(&self, state: WindowState) {
        let _ = self.asked.send(Asked::Noted {
            visible: state.visible,
            focused: state.focused,
        });
    }

    fn emit(&self, channel: &str, payload: &Value) {
        let _ = self.asked.send(Asked::Emitted {
            channel: channel.to_string(),
            payload: payload.clone(),
        });
    }

    fn emit_quit_progress(&self, elapsed_s: u64, saves_state: bool) {
        let _ = self.asked.send(Asked::QuitProgress {
            elapsed_s,
            saves_state,
        });
    }

    fn notify(&self, title: &str, body: &str) {
        let _ = self.asked.send(Asked::Notified {
            title: title.to_string(),
            body: body.to_string(),
        });
    }

    fn exit(&self) {
        // as the production door does: the stop is over before the exit is asked for
        self.lifecycle.finish();
        let _ = self.asked.send(Asked::Exit);
    }

    fn quitting(&self) -> bool {
        self.lifecycle.is_quitting()
    }

    fn stop_finished(&self) -> bool {
        self.lifecycle.is_finished()
    }
}

/// The next fact that answers `want`, within [`PATIENCE`].
pub(crate) fn waits_for(asked: &Receiver<Asked>, mut want: impl FnMut(&Asked) -> bool) -> bool {
    let end = Instant::now() + PATIENCE;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let Ok(fact) = asked.recv_timeout(left) else {
            return false;
        };
        if want(&fact) {
            return true;
        }
    }
}

/// A fact that must not come: one bounded look at what is already there.
pub(crate) fn not_waits_for(asked: &Receiver<Asked>, want: impl Fn(&Asked) -> bool) -> bool {
    // negative assertion: bounded observation window
    thread::sleep(3 * TICK);
    asked.try_iter().take(64).all(|fact| !want(&fact))
}

/// A clipboard door that records what was written to it.
#[derive(Default)]
pub(crate) struct BoardLog {
    pub(crate) written: AtomicBool,
}

impl SecretSink for BoardLog {
    fn write(&self, _secret: &str) -> Result<(), DesktopError> {
        self.written.store(true, Ordering::SeqCst);
        Ok(())
    }
}

impl TokenClipboard for BoardLog {
    fn expire(&self, _now: Instant) {}
}

/// One thing the shell asked of the tray.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Drawn {
    Refreshed,
    Redrawn,
    Said(String),
}

/// A tray that records.
pub(crate) struct TrayLog {
    drawn: Sender<Drawn>,
}

impl TrayLog {
    pub(crate) fn new() -> (Arc<Self>, Receiver<Drawn>) {
        let (drawn, seen) = channel();
        (Arc::new(Self { drawn }), seen)
    }
}

impl TrayView for TrayLog {
    fn refresh(&self, _state: &TrayState, _lang: Lang) -> Result<(), ShellError> {
        let _ = self.drawn.send(Drawn::Refreshed);
        Ok(())
    }

    fn redraw(&self, _state: &TrayState, _lang: Lang) -> Result<(), ShellError> {
        let _ = self.drawn.send(Drawn::Redrawn);
        Ok(())
    }

    fn say(&self, text: &str) {
        let _ = self.drawn.send(Drawn::Said(text.to_string()));
    }
}
