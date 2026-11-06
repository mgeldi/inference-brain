//! Where the user catalog lives: derived from an injected environment, so every layout is checked
//! on every host and no test reads the real home or config directory. The environment is the one
//! `testkit::environment` builds from named pairs, shared with `desktop::scan_tests`. Each test of
//! the XDG rule names `ConfigLayout::Xdg` explicitly, and spells a directory with `root`, so the
//! rule is checked on a Windows target too, where a unix-rooted path is not absolute.
use super::*;
use crate::testkit::environment;

/// A directory `Path::is_absolute` accepts on the target, spelled with slashes: `C:/xdg/config` on
/// Windows, `/xdg/config` elsewhere. `Path` answers for the host the test runs on, so a root that
/// is only unix-rooted counts as relative there and the test would check nothing.
fn root(path: &str) -> String {
    if cfg!(windows) {
        format!("C:/{path}")
    } else {
        format!("/{path}")
    }
}

/// The catalog under `base`, built the way the XDG branch of `user_catalog_path_in` builds it.
fn catalog_under(base: &Path) -> PathBuf {
    base.join("inference-brain").join("catalog.toml")
}

/// The XDG fallback for a `HOME`: `$HOME/.config`, the directory the code derives.
fn home_config(home: &str) -> PathBuf {
    Path::new(home).join(".config")
}

#[test]
fn xdg_config_home_names_the_directory() {
    let xdg = root("xdg/config");
    let home = root("home/user");
    let path = user_catalog_path_in(
        ConfigLayout::Xdg,
        environment(&[("XDG_CONFIG_HOME", xdg.as_str()), ("HOME", home.as_str())]),
    );

    assert_eq!(path, Some(catalog_under(Path::new(&xdg))));
}

#[test]
fn xdg_unset_falls_back_to_home_dot_config() {
    let home = root("home/user");
    let path = user_catalog_path_in(ConfigLayout::Xdg, environment(&[("HOME", home.as_str())]));

    assert_eq!(path, Some(catalog_under(&home_config(&home))));
}

#[test]
fn empty_values_count_as_unset_and_nothing_set_gives_no_path() {
    let home = root("home/user");
    let empty_xdg = user_catalog_path_in(
        ConfigLayout::Xdg,
        environment(&[("XDG_CONFIG_HOME", ""), ("HOME", home.as_str())]),
    );
    assert_eq!(empty_xdg, Some(catalog_under(&home_config(&home))));
    for pairs in [
        &[][..],
        &[("XDG_CONFIG_HOME", ""), ("HOME", "")][..],
        &[("USERPROFILE", "/not/used")][..],
    ] {
        assert_eq!(
            user_catalog_path_in(ConfigLayout::Xdg, environment(pairs)),
            None,
            "{pairs:?}"
        );
    }
}

#[test]
fn appdata_path_on_windows_is_derived_from_an_injected_environment() {
    let appdata = r"C:\Users\someone\AppData\Roaming";
    let path = user_catalog_path_in(
        ConfigLayout::WindowsAppData,
        environment(&[
            ("APPDATA", appdata),
            // The XDG variables mean nothing there.
            ("XDG_CONFIG_HOME", "/xdg"),
            ("HOME", "/home/user"),
        ]),
    );

    assert_eq!(
        path,
        Some(PathBuf::from(
            r"C:\Users\someone\AppData\Roaming\inference-brain\catalog.toml"
        ))
    );
    assert_eq!(
        user_catalog_path_in(ConfigLayout::WindowsAppData, environment(&[("HOME", "/h")])),
        None
    );
    assert_eq!(
        user_catalog_path_in(
            ConfigLayout::WindowsAppData,
            environment(&[("APPDATA", "")])
        ),
        None
    );
}

#[test]
fn the_host_layout_is_the_one_of_the_platform() {
    let layout = ConfigLayout::HOST;

    assert_eq!(
        layout,
        if cfg!(windows) {
            ConfigLayout::WindowsAppData
        } else {
            ConfigLayout::Xdg
        }
    );
}

/// A catalog names programs to run, so which directory it is read from must not depend on where
/// the program was started: a relative variable is ignored, as the XDG specification says.
#[test]
fn a_relative_xdg_config_home_is_ignored() {
    let home = root("home/user");
    let falls_back = user_catalog_path_in(
        ConfigLayout::Xdg,
        environment(&[
            ("XDG_CONFIG_HOME", "relative/config"),
            ("HOME", home.as_str()),
        ]),
    );
    assert_eq!(falls_back, Some(catalog_under(&home_config(&home))));
    for pairs in [
        &[("XDG_CONFIG_HOME", "relative/config")][..],
        &[("XDG_CONFIG_HOME", "./here"), ("HOME", "")][..],
        &[("XDG_CONFIG_HOME", "..")][..],
    ] {
        assert_eq!(
            user_catalog_path_in(ConfigLayout::Xdg, environment(pairs)),
            None,
            "{pairs:?}"
        );
    }
}

#[test]
fn a_relative_home_is_ignored() {
    for pairs in [
        &[("HOME", "home/user")][..],
        &[("HOME", ".")][..],
        &[("HOME", "~")][..],
        &[("XDG_CONFIG_HOME", "relative"), ("HOME", "home/user")][..],
    ] {
        assert_eq!(
            user_catalog_path_in(ConfigLayout::Xdg, environment(pairs)),
            None,
            "{pairs:?}"
        );
    }
    // An absolute `XDG_CONFIG_HOME` does not need a `HOME` at all, and a relative `HOME` does not
    // spoil it.
    let xdg = root("xdg");
    assert_eq!(
        user_catalog_path_in(
            ConfigLayout::Xdg,
            environment(&[("XDG_CONFIG_HOME", xdg.as_str()), ("HOME", "relative")]),
        ),
        Some(catalog_under(Path::new(&xdg)))
    );
}

#[test]
fn a_relative_appdata_is_ignored_and_a_drive_or_share_is_not() {
    for appdata in [
        "AppData\\Roaming",
        "\\Users\\x",
        "C:Users",
        "C:",
        "/unix/style",
        ".",
        "x",
    ] {
        assert_eq!(
            user_catalog_path_in(
                ConfigLayout::WindowsAppData,
                environment(&[("APPDATA", appdata)])
            ),
            None,
            "{appdata}"
        );
    }
    for (appdata, expected) in [
        ("D:\\Roaming", "D:\\Roaming\\inference-brain\\catalog.toml"),
        ("d:/Roaming", "d:/Roaming\\inference-brain\\catalog.toml"),
        (
            "\\\\server\\share\\roaming",
            "\\\\server\\share\\roaming\\inference-brain\\catalog.toml",
        ),
    ] {
        assert_eq!(
            user_catalog_path_in(
                ConfigLayout::WindowsAppData,
                environment(&[("APPDATA", appdata)])
            ),
            Some(PathBuf::from(expected)),
            "{appdata}"
        );
    }
}

#[test]
fn a_trailing_separator_of_appdata_is_not_doubled() {
    for appdata in [
        "C:\\Profiles\\p\\Roaming\\",
        "C:\\Profiles\\p\\Roaming/",
        "C:\\Profiles\\p\\Roaming\\\\",
    ] {
        assert_eq!(
            user_catalog_path_in(
                ConfigLayout::WindowsAppData,
                environment(&[("APPDATA", appdata)])
            ),
            Some(PathBuf::from(
                "C:\\Profiles\\p\\Roaming\\inference-brain\\catalog.toml"
            )),
            "{appdata}"
        );
    }
    // The root of a drive keeps its one separator.
    assert_eq!(
        user_catalog_path_in(
            ConfigLayout::WindowsAppData,
            environment(&[("APPDATA", "C:\\")])
        ),
        Some(PathBuf::from("C:\\inference-brain\\catalog.toml"))
    );
}
