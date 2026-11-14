//! The webview window of the app: built when it is shown, destroyed when it is closed.
//!
//! A webview costs hundreds of megabytes (the owner measured 630 MB for the app with its window
//! open, 12 MB for the old tray app). Closing the window hides it to the tray (AD-4), and what the
//! tray needs is the core, the poller and the icon, not a page. So closing destroys the webview,
//! and the web processes behind it go with it; showing builds a new one from the window's entry in
//! `tauri.conf.json` (`create: false`, so the app starts with none), on the page and at the size
//! the last one closed on, and where it was left on the desktop: its place and size are kept in
//! `window.toml` (`inference_brain::desktop::placement`) at every close and at the end of the run,
//! and a new window — in this run or the next — is put there while a monitor still shows it.
//!
//! The toolkit destroys a window in two steps — the request, and later the event that it is done —
//! and a window of the same label cannot be built in between. [`Gate`] is that gap: a show that
//! comes while a window is closing is remembered and carried out when the toolkit says it is
//! gone, and the last request wins: a close that follows that show takes it back. A window that
//! is closing and already gone from the toolkit means its word was missed, and the next show
//! builds. The gate is pure, so its rules are tested without a toolkit; [`Frame`] does what it
//! says to the real window. Every step runs on the toolkit's main thread (`run_on_main_thread`),
//! so a show, a hide and a destroyed event never interleave.
//!
//! What a new page needs of the core it asks for as every page does (preferences, dashboard and
//! product state by command); the connection is the answer of the command that reports the page
//! has painted (`Shell::app_ready`), because the poller tells a change only.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use inference_brain::desktop::placement::{self, Area, Placement};
use inference_brain::desktop::prefs::Theme;
use tauri::utils::config::WindowConfig;
use tauri::window::Color;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use crate::MAIN_WINDOW;
use crate::shell::Shell;
use crate::webkit;

/// The page the window opens on, before a route is added to it.
const START_PAGE: &str = "index.html";

/// What bringing the window to the front asks of it. A window that is there may be minimized: a
/// second start of the app (the single-instance handler), the tray's "Open" and a notification all
/// end in a show, and a show that only called `show` and `set_focus` left a minimized window in
/// the task bar. Each step is best effort: a window the toolkit will not bring forward
/// is the tray's to open.
pub(crate) trait Forward {
    fn unminimize(&self);
    fn show(&self);
    fn set_focus(&self);
}

impl<R: Runtime> Forward for WebviewWindow<R> {
    fn unminimize(&self) {
        let _ = WebviewWindow::unminimize(self); // best effort: see `Forward`
    }
    fn show(&self) {
        let _ = WebviewWindow::show(self); // best effort: see `Forward`
    }
    fn set_focus(&self) {
        let _ = WebviewWindow::set_focus(self); // best effort: see `Forward`
    }
}

/// Restores a minimized window, shows it and gives it the focus, in that order.
pub(crate) fn bring_forward(window: &impl Forward) {
    window.unminimize();
    window.show();
    window.set_focus();
}

/// What a show asks of the window, given what exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Show {
    /// The window is there: bring it to the front.
    Reveal,
    /// No window: build one.
    Build,
    /// A window is on its way out: it is built when the toolkit says it is gone.
    Later,
}

/// The size a closed window had, in logical pixels, for the next one: the bits of two `f64`, and
/// zero for "not known".
#[derive(Debug, Default)]
struct Size {
    width: AtomicU64,
    height: AtomicU64,
}

/// Where the main window is between a destroy and the toolkit's word that it is done.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    /// A destroy has been asked for and has not been reported done.
    closing: AtomicBool,
    /// A show came while the window was closing.
    reopen: AtomicBool,
    size: Size,
}

impl Gate {
    /// What a show does, and what it leaves to be done once the window is gone.
    ///
    /// A closing window the toolkit no longer has (`exists` is false) is a destroy whose word never
    /// came: nothing is left to wait for, and the label is free. The gate forgets the destroy and
    /// builds, so a missed event costs one window and not the tray's "Open window" for good.
    pub(crate) fn show(&self, exists: bool) -> Show {
        if self.closing.load(Ordering::SeqCst) {
            if exists {
                self.reopen.store(true, Ordering::SeqCst);
                return Show::Later;
            }
            self.closing.store(false, Ordering::SeqCst);
            self.reopen.store(false, Ordering::SeqCst);
            return Show::Build;
        }
        if exists { Show::Reveal } else { Show::Build }
    }

    /// Whether a hide destroys the window now: it must exist, and not be closing already. A hide
    /// that finds the window closing is the last request, and it takes back a show that waited:
    /// the window does not come back after a close.
    pub(crate) fn hide(&self, exists: bool) -> bool {
        if self.closing.load(Ordering::SeqCst) {
            self.reopen.store(false, Ordering::SeqCst);
            return false;
        }
        if exists {
            self.closing.store(true, Ordering::SeqCst);
        }
        exists
    }

    /// The destroy could not be asked for: nothing is closing after all.
    pub(crate) fn hide_failed(&self) {
        self.closing.store(false, Ordering::SeqCst);
    }

    /// The toolkit reports the window gone. Whether a show is waiting for that.
    pub(crate) fn destroyed(&self) -> bool {
        self.closing.store(false, Ordering::SeqCst);
        self.reopen.swap(false, Ordering::SeqCst)
    }

    /// Whether a window exists that a show would only bring forward.
    pub(crate) fn present(&self, exists: bool) -> bool {
        exists && !self.closing.load(Ordering::SeqCst)
    }

    /// Keeps the size the window closed with. A length that is not a size (not a number, or under
    /// a pixel) is not kept, and the next window has the size of the entry.
    pub(crate) fn remember_size(&self, width: f64, height: f64) {
        let kept = |length: f64| {
            if length.is_finite() && length >= 1.0 {
                length.to_bits()
            } else {
                0
            }
        };
        self.size.width.store(kept(width), Ordering::SeqCst);
        self.size.height.store(kept(height), Ordering::SeqCst);
    }

    /// The size the last window closed with, once there was one.
    pub(crate) fn size(&self) -> Option<(f64, f64)> {
        let width = self.size.width.load(Ordering::SeqCst);
        let height = self.size.height.load(Ordering::SeqCst);
        (width != 0 && height != 0).then(|| (f64::from_bits(width), f64::from_bits(height)))
    }
}

/// The page address for a route: the start page, with the route as its fragment (the app's router
/// reads the fragment).
pub(crate) fn page_for(route: Option<&str>) -> PathBuf {
    match route {
        Some(route) => PathBuf::from(format!("{START_PAGE}#{route}")),
        None => PathBuf::from(START_PAGE),
    }
}

/// The window of the main label, and what is done to it. Cheap to clone: it is moved into the
/// closure that runs on the main thread.
pub(crate) struct Frame<R: Runtime> {
    app: AppHandle<R>,
    shell: Weak<Shell>,
    gate: Arc<Gate>,
}

impl<R: Runtime> Clone for Frame<R> {
    fn clone(&self) -> Self {
        Self {
            app: self.app.clone(),
            shell: Weak::clone(&self.shell),
            gate: Arc::clone(&self.gate),
        }
    }
}

impl<R: Runtime> Frame<R> {
    pub(crate) fn new(app: AppHandle<R>, shell: Weak<Shell>, gate: Arc<Gate>) -> Self {
        Self { app, shell, gate }
    }

    fn window(&self) -> Option<WebviewWindow<R>> {
        self.app.get_webview_window(MAIN_WINDOW)
    }

    /// Shows the window and gives it the focus; builds it first if there is none.
    pub(crate) fn show(&self) {
        match self.gate.show(self.window().is_some()) {
            Show::Reveal => self.reveal(),
            Show::Build => {
                self.build();
            }
            Show::Later => {}
        }
    }

    /// Destroys the window, after keeping the page and the size it had.
    pub(crate) fn hide(&self) {
        let window = self.window();
        if !self.gate.hide(window.is_some()) {
            return;
        }
        let Some(window) = window else {
            return;
        };
        self.remember(&window);
        webkit::end_web_process(&window);
        if let Err(error) = window.destroy() {
            self.gate.hide_failed();
            say!("inference-brain: the window was not destroyed: {error}");
            // best effort: a window that cannot be destroyed is at least off the screen
            let _ = window.hide();
        }
    }

    /// The toolkit says the window is gone: a show that waited for that is carried out now, and the
    /// shell is told that the window is on screen after all (the destroy had told it the opposite).
    pub(crate) fn destroyed(&self) {
        if self.gate.destroyed()
            && self.build()
            && let Some(shell) = self.shell.upgrade()
        {
            shell.window_rebuilt();
        }
    }

    fn reveal(&self) {
        let Some(window) = self.window() else {
            return;
        };
        bring_forward(&window);
    }

    /// Builds the window on the page the last one closed on, shows it and gives it the focus.
    /// Whether it was built.
    fn build(&self) -> bool {
        let route = self.shell.upgrade().and_then(|shell| shell.route());
        match self.create(route.as_deref()) {
            Ok(window) => {
                bring_forward(&window);
                true
            }
            Err(error) => {
                say!("inference-brain: the window was not built: {error}");
                false
            }
        }
    }

    /// A new window from the entry of `tauri.conf.json`, on `route`, at the size of the last and
    /// at the size of the run ([`Frame::zoom`]).
    pub(crate) fn create(&self, route: Option<&str>) -> tauri::Result<WebviewWindow<R>> {
        let config = self.window_config(route)?;
        let window = WebviewWindowBuilder::from_config(&self.app, &config)?.build()?;
        // The page sets its theme once its script runs; until then the window and the webview show
        // their own background, white by default, which a cold WebView2 shows for a moment.
        // The window is still hidden here, so it is shown on the ground of the theme it will draw.
        let theme = self
            .shell
            .upgrade()
            .map_or(Theme::System, |shell| shell.theme());
        let dark = window
            .theme()
            .is_ok_and(|shown| shown == tauri::Theme::Dark);
        if let Err(error) = window.set_background_color(Some(ground_of(theme, dark))) {
            say!("inference-brain: the window's background was not set: {error}");
        }
        self.zoom(self.size_of_the_run());
        self.place(&window);
        Ok(window)
    }

    /// Puts a window that is still hidden where the last one was left (`window.toml`), when a
    /// monitor of this moment shows that place; otherwise it stays where the toolkit put it.
    fn place(&self, window: &WebviewWindow<R>) {
        let Some(placement) = self
            .placement_file()
            .and_then(|path| placement::load(&path))
        else {
            return;
        };
        let monitors: Vec<Area> = window
            .available_monitors()
            .unwrap_or_default()
            .iter()
            .map(|monitor| Area {
                x: monitor.position().x,
                y: monitor.position().y,
                width: monitor.size().width,
                height: monitor.size().height,
            })
            .collect();
        if !placement.shows_on(&monitors) {
            return;
        }
        // the position first: a monitor of another scale changes the size the move leaves
        let moved = window
            .set_position(PhysicalPosition::new(placement.x, placement.y))
            .and_then(|()| window.set_size(PhysicalSize::new(placement.width, placement.height)));
        if let Err(error) = moved {
            say!("inference-brain: the window was not put where it was left: {error}");
        }
    }

    /// Writes where the window is now to `window.toml`, for the next window of this run and of the
    /// next one. A window that is not there, or whose frame cannot be read, leaves the file alone.
    pub(crate) fn keep_placement(&self) {
        if let Some(window) = self.window() {
            self.keep_placement_of(&window);
        }
    }

    fn keep_placement_of(&self, window: &WebviewWindow<R>) {
        let (Some(path), Ok(position), Ok(size)) = (
            self.placement_file(),
            window.outer_position(),
            // the inner size, which is what `set_size` sets: the outer one grew the window by its
            // frame at every reopening
            window.inner_size(),
        ) else {
            return;
        };
        // a minimized window reports a place off every monitor; the last real one is kept
        if window.is_minimized().unwrap_or(false) {
            return;
        }
        let placement = Placement {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        };
        if let Err(error) = placement::save(&path, &placement) {
            say!("inference-brain: {error}");
        }
    }

    fn placement_file(&self) -> Option<PathBuf> {
        self.shell
            .upgrade()
            .and_then(|shell| shell.placement_file())
    }

    /// The size the run is at: the factor the person left in `ui.toml`, and the window's own 100 %
    /// for a run whose core is not there to ask.
    fn size_of_the_run(&self) -> f64 {
        self.shell.upgrade().map_or(1.0, |shell| shell.size_zoom())
    }

    /// Zooms the window's webview by `factor`: the whole page — text, spacing, controls, and the
    /// width in CSS pixels the page lays out at. A window that is not there is not zoomed; the
    /// next one is built at the factor of the run. A toolkit that refuses the factor is said.
    pub(crate) fn zoom(&self, factor: f64) {
        let Some(window) = self.window() else {
            return;
        };
        if let Err(error) = window.set_zoom(factor) {
            say!("inference-brain: the window was not zoomed to {factor}: {error}");
        }
    }

    /// The entry of `tauri.conf.json` for the main window, with the start page replaced by the
    /// page of `route` and the size by the one the last window closed with, when there was one.
    pub(crate) fn window_config(&self, route: Option<&str>) -> tauri::Result<WindowConfig> {
        let mut config = self
            .app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == MAIN_WINDOW)
            .cloned()
            .ok_or(tauri::Error::WindowNotFound)?;
        config.url = WebviewUrl::App(page_for(route));
        if let Some((width, height)) = self.gate.size() {
            config.width = width;
            config.height = height;
        }
        Ok(config)
    }

    /// The page and the size the window closes with. A window whose address cannot be read leaves
    /// what was kept before.
    fn remember(&self, window: &WebviewWindow<R>) {
        if let (Ok(url), Some(shell)) = (window.url(), self.shell.upgrade()) {
            shell.remember_route(url.fragment());
        }
        if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) {
            let logical = size.to_logical::<f64>(scale);
            self.gate.remember_size(logical.width, logical.height);
        }
        self.keep_placement_of(window);
    }
}

/// The page's ground (`--ib-ground` of `desktop/ui/src/styles/tokens.css`) for the theme the person
/// chose, `system_dark` the desktop's own setting when the choice is the system's.
pub(crate) fn ground_of(theme: Theme, system_dark: bool) -> Color {
    let dark = match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::System => system_dark,
    };
    if dark {
        Color(0x08, 0x09, 0x0A, 0xFF)
    } else {
        Color(0xF1, 0xF1, 0xF3, 0xFF)
    }
}
