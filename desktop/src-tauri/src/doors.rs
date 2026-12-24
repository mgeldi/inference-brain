//! The doors of the shell to the toolkit: the window, the clipboard and the event sink.
//!
//! Each is the production side of a trait the shell's decisions are written against ([`Door`],
//! [`Pasteboard`], [`EventSink`]), and each is generic over the toolkit's runtime, so the same code
//! runs on the real window (`Wry`) and on the mock runtime of the tests. They are made before the
//! toolkit is up and armed with its handle once `setup` runs ([`arm_once`]).

use std::sync::{Arc, OnceLock, Weak};

use inference_brain::desktop::{DesktopEvent, EventSink, WindowState};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::clipboard::{Pasteboard, fingerprint};
use crate::commands::ShellError;
use crate::platform::webview2;
use crate::shell::Shell;
use crate::text::Lang;
use crate::webview::{Frame, Gate};
use crate::window::{Door, Lifecycle};
use crate::{MAIN_WINDOW, QUIT_PROGRESS};

/// Arms one of the shell's `OnceLock` doors. Each is armed once per run, by the order of `setup`;
/// a second arm is a bug in that order, so it is said on stderr and the first value is kept
/// (rule 8: a failure is not swallowed).
pub(crate) fn arm_once<T>(slot: &OnceLock<T>, value: T, what: &str) {
    if slot.set(value).is_err() {
        say!("inference-brain: {what} was armed twice; the first value is the one in use");
    }
}

/// What the core publishes, forwarded to the shell: the shell puts it on the window's channel and,
/// for a notice a person should hear, in the desktop's notification centre.
#[derive(Default)]
pub(crate) struct Sink {
    shell: OnceLock<Weak<Shell>>,
}

impl Sink {
    /// The shell the events go to. Armed before the core starts, so the notices a start emits are
    /// already events of the window.
    pub(crate) fn arm(&self, shell: &Arc<Shell>) {
        arm_once(&self.shell, Arc::downgrade(shell), "the sink's shell");
    }
}

impl EventSink for Sink {
    fn emit(&self, event: DesktopEvent) {
        if let Some(shell) = self.shell.get().and_then(Weak::upgrade) {
            shell.publish(event);
        }
    }

    fn rest(&self, resting: bool) {
        if let Some(shell) = self.shell.get().and_then(Weak::upgrade) {
            shell.rest(resting);
        }
    }
}

/// The door a window decision knocks on: the toolkit object of the run, and the shell that owns the
/// daemon behind it. The window itself comes and goes (`webview`): this door builds it when it is
/// shown and destroys it when it is closed.
pub(crate) struct WindowDoor<R: Runtime> {
    app: OnceLock<AppHandle<R>>,
    shell: OnceLock<Weak<Shell>>,
    lifecycle: Arc<Lifecycle>,
    gate: Arc<Gate>,
}

impl<R: Runtime> WindowDoor<R> {
    /// A door that shares the stop's progress with the shell.
    pub(crate) fn new(lifecycle: Arc<Lifecycle>) -> Self {
        Self {
            app: OnceLock::new(),
            shell: OnceLock::new(),
            lifecycle,
            gate: Arc::new(Gate::default()),
        }
    }

    /// The handles of the run: the shell behind the door and the toolkit under it.
    pub(crate) fn arm(&self, shell: &Arc<Shell>, app: &AppHandle<R>) {
        arm_once(&self.app, app.clone(), "the door's window");
        arm_once(&self.shell, Arc::downgrade(shell), "the door's shell");
    }

    fn window(&self) -> Option<tauri::WebviewWindow<R>> {
        self.app
            .get()
            .and_then(|app| app.get_webview_window(MAIN_WINDOW))
    }

    fn shell(&self) -> Option<Arc<Shell>> {
        self.shell.get().and_then(Weak::upgrade)
    }

    /// What is done to the window, to be moved to the toolkit's main thread.
    fn frame(&self) -> Option<Frame<R>> {
        let app = self.app.get()?.clone();
        let shell = self.shell.get()?.clone();
        Some(Frame::new(app, shell, Arc::clone(&self.gate)))
    }

    /// Runs `step` on the toolkit's main thread, where a show, a hide and the toolkit's own events
    /// are one at a time. A door that is not armed yet does nothing; a main thread that cannot be
    /// reached is said once.
    fn on_main_thread(&self, what: &str, step: impl FnOnce(&Frame<R>) + Send + 'static) {
        let (Some(frame), Some(app)) = (self.frame(), self.app.get()) else {
            return;
        };
        if let Err(error) = app.run_on_main_thread(move || step(&frame)) {
            say!("inference-brain: the window was not asked to {what}: {error}");
        }
    }
}

impl<R: Runtime> Door for WindowDoor<R> {
    fn main_label(&self) -> &'static str {
        MAIN_WINDOW
    }

    fn language(&self) -> Lang {
        self.shell().map_or(Lang::En, |shell| shell.language())
    }

    fn show_main(&self) {
        self.on_main_thread("show", Frame::show);
    }

    fn hide_main(&self) {
        self.on_main_thread("hide", Frame::hide);
    }

    fn zoom(&self, factor: f64) {
        self.on_main_thread("zoom", move |frame| frame.zoom(factor));
    }

    fn has_window(&self) -> bool {
        self.gate.present(self.window().is_some())
    }

    fn window_destroyed(&self) {
        self.on_main_thread("build again", Frame::destroyed);
    }

    fn rest(&self, resting: bool) {
        if let Some(window) = self.window() {
            webview2::rest(&window, resting);
        }
    }

    fn is_visible(&self) -> bool {
        self.window().is_some_and(|window| {
            window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
        })
    }

    fn is_focused(&self) -> bool {
        self.window()
            .is_some_and(|window| window.is_focused().unwrap_or(true))
    }

    fn note_window(&self, state: WindowState) {
        if let Some(shell) = self.shell() {
            shell.set_window_state(state);
        }
    }

    fn emit(&self, channel: &str, payload: &Value) {
        let Some(app) = self.app.get() else {
            return;
        };
        // best effort: a webview that is gone has no listener, and the tray shows the state
        let _ = app.emit(channel, payload);
    }

    fn emit_quit_progress(&self, elapsed_s: u64, saves_state: bool) {
        self.emit(
            QUIT_PROGRESS,
            &json!({ "elapsed_s": elapsed_s, "saves_state": saves_state }),
        );
    }

    fn notify(&self, title: &str, body: &str) {
        let Some(app) = self.app.get() else {
            say!("inference-brain: {title}: {body}");
            return;
        };
        // Linux names the sender itself (`notify`); the other systems name it from the bundle.
        #[cfg(target_os = "linux")]
        crate::notify::show(title, body, &app.config().identifier);
        #[cfg(not(target_os = "linux"))]
        show_through_plugin(app, title, body);
    }

    fn exit(&self) {
        // the stop is over before the exit is asked for: the request is held while one runs
        self.lifecycle.finish();
        // a window still open at the end of the run is where the next run opens it
        self.on_main_thread("keep its place", Frame::keep_placement);
        if let Some(app) = self.app.get() {
            app.exit(0);
        }
    }

    fn quitting(&self) -> bool {
        self.lifecycle.is_quitting()
    }

    fn stop_finished(&self) -> bool {
        self.lifecycle.is_finished()
    }
}

/// The notification plugin's own call, for the systems that name the sender from the application
/// bundle (macOS) or its user model id (Windows). Linux sends its own (`notify`), because the
/// plugin would name the sender after the executable.
#[cfg(not(target_os = "linux"))]
fn show_through_plugin<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    let shown = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(ShellError::window);
    if let Err(error) = shown {
        say!("inference-brain: {title}: {body} ({error})");
    }
}

/// The clipboard of the desktop, through the plugin: Rust puts the token there, the webview never
/// holds it (AD-3). The plugin's own handle is the toolkit's, so the board is armed with the app.
pub(crate) struct AppBoard<R: Runtime> {
    app: OnceLock<AppHandle<R>>,
}

impl<R: Runtime> Default for AppBoard<R> {
    fn default() -> Self {
        Self {
            app: OnceLock::new(),
        }
    }
}

impl<R: Runtime> AppBoard<R> {
    pub(crate) fn arm(&self, app: &AppHandle<R>) {
        arm_once(&self.app, app.clone(), "the clipboard's window");
    }

    fn handle(&self) -> Result<&AppHandle<R>, ShellError> {
        self.app
            .get()
            .ok_or_else(|| ShellError::window("no window of this run is left to hold a clipboard"))
    }
}

impl<R: Runtime> Pasteboard for Arc<AppBoard<R>> {
    fn put(&self, text: &str) -> Result<(), ShellError> {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        self.handle()?
            .clipboard()
            .write_text(text.to_string())
            .map_err(ShellError::window)
    }

    fn holds(&self, print: u64) -> bool {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        self.handle()
            .ok()
            .and_then(|app| app.clipboard().read_text().ok())
            .is_some_and(|text| fingerprint(&text) == print)
    }

    fn clear(&self) -> Result<(), ShellError> {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        self.handle()?
            .clipboard()
            .clear()
            .map_err(ShellError::window)
    }
}
