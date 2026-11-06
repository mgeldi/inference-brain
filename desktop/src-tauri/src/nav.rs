//! The navigation guard: the window shows the app's own pages and nothing else.
//!
//! The main webview has the capability file's permissions on the origin the app is served from, and
//! no remote URL gets IPC. A page that navigated the window to a remote address would still take
//! the window over, with the app's frame around somebody else's page — a link in text from the
//! Hugging Face search (a later task) is enough. So every navigation passes [`navigation_allowed`]:
//! the app's own origin, and the dev server of a dev build, are let through; an `http` or `https`
//! address opens in the system browser instead, and anything else is dropped.

use std::sync::Arc;

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime, Url};

use crate::shell::Shell;

/// Whether the window may navigate to `url`: the page of the app itself (`tauri://localhost` on
/// Linux and macOS, `http://tauri.localhost` on Windows), a blank page, and in a dev build the
/// dev server's origin.
pub(crate) fn navigation_allowed(url: &Url, dev_server: Option<&Url>) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => {
            url.host_str() == Some("tauri.localhost")
                || dev_server.is_some_and(|dev| same_origin(url, dev))
        }
        "about" => url.as_str() == "about:blank",
        _ => false,
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// The plugin that applies [`navigation_allowed`] to every webview of the app.
pub(crate) fn guard<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("navigation-guard")
        .on_navigation(|webview, url| {
            let app = webview.app_handle();
            let dev = tauri::is_dev()
                .then(|| app.config().build.dev_url.clone())
                .flatten();
            if navigation_allowed(url, dev.as_ref()) {
                return true;
            }
            if let Some(shell) = app.try_state::<Arc<Shell>>() {
                shell.open_external(url.as_str());
            }
            false
        })
        .build()
}
