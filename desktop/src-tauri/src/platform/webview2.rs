//! What the shell asks of WebView2 that Tauri does not give it.
//!
//! A window nobody looks at (minimised, or beside the work and unfocused for a minute) keeps its page,
//! and WebView2 keeps the page's caches in memory beside it. [`rest`] sets the engine's memory target
//! to `Low`, so it gives back what it can build again; the page's scripts and its state stay, and
//! the page is still drawn. The window that is looked at again asks for the normal target. A window
//! closed to the tray needs none of this: its webview is destroyed (`webview.rs`). Only Windows has
//! the engine; elsewhere the call is a no-op.

use tauri::{Runtime, WebviewWindow};

/// Sets the memory target of `window`'s webview: low while nobody looks at it. An engine too
/// old to have the setting keeps its memory, and that is said once per change.
#[cfg(windows)]
pub(crate) fn rest<R: Runtime>(window: &WebviewWindow<R>, resting: bool) {
    let asked = window.with_webview(move |platform| {
        if let Err(error) = set_memory_target(&platform.controller(), resting) {
            say!("inference-brain: the webview's memory target was not set: {error}");
        }
    });
    if let Err(error) = asked {
        say!("inference-brain: the webview was not asked for its memory: {error}");
    }
}

#[cfg(windows)]
fn set_memory_target(
    controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
    low: bool,
) -> windows_core::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        ICoreWebView2_19,
    };
    use windows_core::Interface;

    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    // SAFETY: `controller` is the live controller the toolkit handed this closure on the thread that
    // owns the webview, which is where both calls must be made; the level is one of the two the
    // interface defines.
    unsafe {
        let webview: ICoreWebView2_19 = controller.CoreWebView2()?.cast()?;
        webview.SetMemoryUsageTargetLevel(level)
    }
}

/// The engine of the other systems has no such setting that this shell knows of.
#[cfg(not(windows))]
pub(crate) fn rest<R: Runtime>(_window: &WebviewWindow<R>, _resting: bool) {}
