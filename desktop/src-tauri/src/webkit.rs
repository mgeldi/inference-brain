//! What the shell asks of WebKitGTK that Tauri does not give it.
//!
//! WebKitGTK keeps the web process of a window that was closed: the page is gone, the process stays
//! (measured for seven minutes, `docs/development.md`, "Memory in the tray"), so destroying the
//! window alone leaves a hundred megabytes behind in the tray. [`end_web_process`] ends it first,
//! through the one door WebKit has for that, `webkit_web_view_terminate_web_process`. The webview is
//! destroyed right after, so nothing is left to show the page that was ended. Only Linux has the
//! engine; elsewhere the call is a no-op.

use tauri::{Runtime, WebviewWindow};

/// Ends the web process of `window`'s webview, on the toolkit's main thread. The window is about to
/// be destroyed; a failure to ask is said once, and the destroy goes on.
#[cfg(target_os = "linux")]
pub(crate) fn end_web_process<R: Runtime>(window: &WebviewWindow<R>) {
    use webkit2gtk::WebViewExt;
    let asked = window.with_webview(|platform| platform.inner().terminate_web_process());
    if let Err(error) = asked {
        say!("inference-brain: the web process was not ended: {error}");
    }
}

/// The engine of the other systems keeps no process behind a closed window that this shell knows of.
#[cfg(not(target_os = "linux"))]
pub(crate) fn end_web_process<R: Runtime>(_window: &WebviewWindow<R>) {}
