//! The person's own configuration and state directories, and `app.toml` in them. They sit below
//! every layer that names a file there (the desktop app, the hibernation policy beside `app.toml`),
//! so no layer reaches up into `app` for a path.

use super::refuse_in_test_process;
use std::path::PathBuf;

/// `$var`, else `$HOME/fallback`, as the XDG base directories are named.
#[cfg(unix)]
pub(crate) fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback)
        })
}

/// Windows keeps every such directory under `%LOCALAPPDATA%`.
#[cfg(windows)]
pub(crate) fn xdg_dir(_var: &str, _fallback: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// The person's own `app.toml`. A test never reads or saves it (`refuse_in_test_process`): it
/// names a file of its own (`DesktopOptions::app_config`, `--app-config`).
pub(crate) fn app_config_path() -> PathBuf {
    refuse_in_test_process(
        "app.toml (~/.config/inference-brain/app.toml)",
        "name an app.toml of the test's own (`DesktopOptions::app_config`, `--app-config`)",
    );
    xdg_dir("XDG_CONFIG_HOME", ".config").join("inference-brain/app.toml")
}
