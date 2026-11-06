//! The resolvers of the person's own directories refuse a test. `DesktopCore::start` and
//! `run_app` fall back to them when a test leaves a path out (no `app.toml`, no state directory,
//! no autostart directory), and a core that did would read the owner's `app.toml`, take the
//! owner's `app.lock` or write a "Start at login" entry that starts the test binary at the next
//! login. Each fails at the call and names what to pass instead.

use super::config;

#[test]
#[should_panic(expected = "person's real app.toml")]
fn a_test_cannot_resolve_the_real_app_toml() {
    let _path = config::app_config_path();
}

#[test]
#[should_panic(expected = "person's real state directory")]
fn a_test_cannot_resolve_the_real_state_directory() {
    let _path = config::app_state_dir();
}

#[cfg(unix)]
#[test]
#[should_panic(expected = "person's real autostart directory")]
fn a_test_cannot_resolve_the_real_autostart_directory() {
    let _path = config::xdg_autostart_dir();
}
