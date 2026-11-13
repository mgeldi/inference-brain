//! The removal of everything the product keeps for one person, for `ib uninstall-data --yes`, which
//! the Windows uninstaller runs when its box "Also delete models, engines and settings" is ticked
//! (WIN-274, WIN-275).
//!
//! [`data_places`] names the folders from the same resolvers the product writes them with: the data
//! root (`ProductPaths`: models, engines, logs, downloads), the settings folder beside `app.toml`,
//! the folder of the user catalog and, on Windows, the folder of the control socket below
//! `%ProgramData%` (`IB-<hash of the user's SID>`). [`remove_places`] deletes each one with
//! `std::fs::remove_dir_all`, which on Windows reaches paths beyond 260 characters (it walks by
//! handle and gives a long root the `\\?\` form), where the uninstaller's own `RMDir /r` stopped.
//!
//! Nothing outside these folders is touched: not a model file added from another folder, not the
//! gateway key in the Credential Manager or the keyring. A test never resolves the real places
//! (`refuse_in_test_process`); it calls [`places_in`] with an environment of its own and
//! [`remove_places`] on a `TempDir`. Every platform; the socket folder is Windows only, since the
//! Unix runtime directory is the session's own and goes with it.

use super::ProductError;
use super::paths::data_root_in;
use crate::platform::paths::{refuse_in_test_process, user_catalog_path};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// The leaf name of the settings and catalog folders (`%LOCALAPPDATA%\inference-brain`,
/// `%APPDATA%\inference-brain`, `~/.config/inference-brain`).
const SETTINGS_LEAF: &str = "inference-brain";
/// The prefix of the control-socket folder `platform::paths::socket_in_common_root` names.
const SOCKET_DIR_PREFIX: &str = "IB-";

/// What happened to one folder.
#[derive(Debug)]
pub(crate) enum Removal {
    Removed,
    /// There was nothing to delete.
    Absent,
    Failed(io::Error),
}

/// The person's own folders, resolved from the process environment and the real socket path.
///
/// # Errors
///
/// When no variable names the data root, or the socket path cannot be derived.
pub(crate) fn data_places() -> Result<Vec<PathBuf>, ProductError> {
    refuse_in_test_process(
        "product data directory (~/.local/share/inference-brain, Windows %LOCALAPPDATA%\\InferenceBrain)",
        "call `places_in` with an environment of the test's own and `remove_places` on a TempDir",
    );
    #[cfg(windows)]
    let socket = Some(
        crate::platform::paths::default_control_socket_path()
            .map_err(|error| ProductError::SocketPath(super::Cause::new(error)))?,
    );
    #[cfg(not(windows))]
    let socket: Option<PathBuf> = None;
    places_in(|name| std::env::var_os(name), socket.as_deref())
}

/// The folders for `environment` and the control socket `socket`: the data root, the settings
/// folder, the user catalog's folder and the socket's folder when it is the product's own
/// (`IB-...`). Each once, each absolute; a folder the environment does not name is left out.
///
/// # Errors
///
/// When no variable names the data root, or it is not absolute.
pub(crate) fn places_in<F>(
    environment: F,
    socket: Option<&Path>,
) -> Result<Vec<PathBuf>, ProductError>
where
    F: Fn(&str) -> Option<OsString>,
{
    let mut places = vec![data_root_in(&environment)?];
    let settings = settings_dir_in(&environment);
    let catalog =
        user_catalog_path(&environment).and_then(|path| path.parent().map(Path::to_path_buf));
    let socket_dir = socket
        .and_then(Path::parent)
        .filter(|dir| {
            dir.file_name()
                .and_then(|leaf| leaf.to_str())
                .is_some_and(|leaf| leaf.starts_with(SOCKET_DIR_PREFIX))
        })
        .map(Path::to_path_buf);
    for place in [settings, catalog, socket_dir].into_iter().flatten() {
        if place.is_absolute() && !places.contains(&place) {
            places.push(place);
        }
    }
    Ok(places)
}

/// The folder of `app.toml` and the catalog the app keeps: `%LOCALAPPDATA%\inference-brain` on
/// Windows, `$XDG_CONFIG_HOME/inference-brain` (else `~/.config/inference-brain`) elsewhere, as
/// `platform::paths::xdg_dir` names it.
fn settings_dir_in<F>(environment: &F) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    let set = |name: &str| environment(name).filter(|value| !value.is_empty());
    let base = if cfg!(windows) {
        set("LOCALAPPDATA").map(PathBuf::from)
    } else {
        set("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".config")))
    };
    base.map(|dir| dir.join(SETTINGS_LEAF))
}

/// Deletes each folder with everything in it, long paths included, and says what happened to it.
/// A failure does not stop the others.
pub(crate) fn remove_places(places: &[PathBuf]) -> Vec<(PathBuf, Removal)> {
    places
        .iter()
        .map(|place| (place.clone(), remove_place(place)))
        .collect()
}

fn remove_place(place: &Path) -> Removal {
    match std::fs::symlink_metadata(place) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Removal::Absent,
        Err(error) => Removal::Failed(error),
        Ok(_) => match std::fs::remove_dir_all(place) {
            Ok(()) => Removal::Removed,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Removal::Absent,
            Err(error) => Removal::Failed(error),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{TempDir, environment};

    #[test]
    #[should_panic(expected = "a test reached the person's real product data directory")]
    fn a_test_cannot_resolve_the_real_places() {
        let _ = data_places();
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_places_are_the_data_root_the_two_settings_folders_and_the_socket_folder() {
        let socket = Path::new(r"C:\ProgramData\IB-0123456789abcdef01234567\control.sock");
        let places = places_in(
            environment(&[
                ("LOCALAPPDATA", r"C:\Users\user\AppData\Local"),
                ("APPDATA", r"C:\Users\user\AppData\Roaming"),
            ]),
            Some(socket),
        )
        .unwrap();
        assert_eq!(
            places,
            [
                r"C:\Users\user\AppData\Local\InferenceBrain",
                r"C:\Users\user\AppData\Local\inference-brain",
                r"C:\Users\user\AppData\Roaming\inference-brain",
                r"C:\ProgramData\IB-0123456789abcdef01234567",
            ]
            .map(PathBuf::from)
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_places_are_the_data_root_and_the_settings_folder_once() {
        let places = places_in(
            environment(&[("HOME", "/home/user")]),
            Some(Path::new("/run/user/1000/inference-brain/control.sock")),
        )
        .unwrap();
        assert_eq!(
            places,
            [
                "/home/user/.local/share/inference-brain",
                "/home/user/.config/inference-brain"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn a_socket_outside_a_folder_of_its_own_is_never_a_place() {
        let root = if cfg!(windows) { r"C:\data" } else { "/data" };
        let variable = if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "XDG_DATA_HOME"
        };
        let places = places_in(
            environment(&[(variable, root)]),
            Some(&Path::new(root).join("Temp").join("control.sock")),
        )
        .unwrap();
        assert!(
            places.iter().all(|place| !place.ends_with("Temp")),
            "{places:?}"
        );
    }

    #[test]
    fn every_folder_goes_with_what_is_in_it_and_a_missing_one_is_absent() {
        let temp = TempDir::new("data-removal");
        let root = temp.path().join("InferenceBrain");
        std::fs::create_dir_all(root.join("runtimes").join("vllm")).unwrap();
        std::fs::write(root.join("runtimes").join("vllm").join("LICENSE.txt"), "x").unwrap();
        let missing = temp.path().join("inference-brain");
        let outcomes = remove_places(&[root.clone(), missing]);
        assert!(matches!(outcomes[0].1, Removal::Removed), "{outcomes:?}");
        assert!(matches!(outcomes[1].1, Removal::Absent), "{outcomes:?}");
        assert!(!root.exists());
        assert!(temp.path().exists());
    }

    /// WIN-274: the uninstaller's `RMDir /r` left files whose full path was beyond 260 characters.
    #[cfg(windows)]
    #[test]
    fn a_file_beyond_the_windows_path_limit_goes_too() {
        let temp = TempDir::new("data-removal-long");
        let root = temp.path().join("InferenceBrain");
        let mut deep = root.join("runtimes");
        while deep.as_os_str().len() < 300 {
            deep.push("site-packages-with-a-long-name");
        }
        std::fs::create_dir_all(&deep).unwrap();
        let file = deep.join("LICENSE.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(file.as_os_str().len() > 260);
        let outcomes = remove_places(std::slice::from_ref(&root));
        assert!(matches!(outcomes[0].1, Removal::Removed), "{outcomes:?}");
        assert!(!root.exists());
    }
}
