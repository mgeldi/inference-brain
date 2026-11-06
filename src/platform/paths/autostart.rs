//! The directory a desktop session reads for programs to start with it, and the one place that
//! names the real one.
//!
//! `autostart_dir_in` derives it from an injected environment, so the rule is checked on any host
//! and no test reads the real home. `session_autostart_dir` is the same rule over this process's
//! environment: the person's own `~/.config/autostart`, which no test may touch. In a test process
//! (`test_process`: the library's unit tests, an integration test, the desktop shell's tests) it
//! answers `None`, so a service that was not given a directory fails with its typed error and
//! writes nothing. The code under test takes the directory as a parameter
//! (`desktop::start::Tuning::autostart_dir`, the product service's `with_autostart_dir`) and the
//! test passes a `TempDir`.

use super::test_process::is_test_process;
use std::ffi::OsString;
use std::path::PathBuf;

/// `$XDG_CONFIG_HOME/autostart`, else `$HOME/.config/autostart`, from `environment` alone. A
/// variable that is set empty counts as unset; with neither there is no directory.
fn autostart_dir_in<F>(environment: F) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    let set = |name: &str| environment(name).filter(|value| !value.is_empty());
    let config_home = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(config_home.join("autostart"))
}

/// The autostart directory of the user this process runs as, from its environment; `None` when no
/// variable names one, and always `None` in a test process.
pub(crate) fn session_autostart_dir() -> Option<PathBuf> {
    if is_test_process() {
        return None;
    }
    autostart_dir_in(|name| std::env::var_os(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::environment;

    #[test]
    fn the_config_home_names_the_directory_and_home_is_the_fallback() {
        assert_eq!(
            autostart_dir_in(environment(&[
                ("XDG_CONFIG_HOME", "/xdg/config"),
                ("HOME", "/home/user"),
            ])),
            Some(PathBuf::from("/xdg/config/autostart"))
        );
        assert_eq!(
            autostart_dir_in(environment(&[("HOME", "/home/user")])),
            Some(PathBuf::from("/home/user/.config/autostart"))
        );
    }

    #[test]
    fn a_variable_set_empty_is_unset_and_no_variable_names_no_directory() {
        assert_eq!(
            autostart_dir_in(environment(&[
                ("XDG_CONFIG_HOME", ""),
                ("HOME", "/home/user"),
            ])),
            Some(PathBuf::from("/home/user/.config/autostart"))
        );
        assert_eq!(
            autostart_dir_in(environment(&[("XDG_CONFIG_HOME", ""), ("HOME", "")])),
            None
        );
        assert_eq!(autostart_dir_in(environment(&[])), None);
    }

    #[test]
    fn a_test_process_is_given_no_real_autostart_directory() {
        assert_eq!(session_autostart_dir(), None);
    }
}
