//! The per-user locations the product owns. `ProductPaths` names the data root and what lives under
//! it (the catalog, the state and credentials files, the runtimes, models, staging, downloads, feed
//! and log directories) and the control socket.
//!
//! `from_root` derives every path from one root. `default_for_user` chooses the root under the
//! user's data directory, not the checkout: on Unix `$XDG_DATA_HOME/inference-brain`, else
//! `~/.local/share/inference-brain`; on Windows `%LOCALAPPDATA%\InferenceBrain`. A relative root is
//! refused. The socket path comes from `platform::paths`, not from the root.
//!
//! The data root is the person's own place, so a test process never gets it: `default_for_user`
//! refuses one (`platform::paths::refuse_in_test_process`) and a test names a root of its own with
//! `from_root`. The rule that picks the root, `data_root_in`, takes its environment as an argument
//! and is tested that way.

use super::{Cause, ProductError};
use crate::platform::fs::ordinary_path;
use crate::platform::paths::refuse_in_test_process;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductPaths {
    pub root: PathBuf,
    pub catalog: PathBuf,
    pub state: PathBuf,
    pub credentials: PathBuf,
    pub runtimes: PathBuf,
    pub models: PathBuf,
    pub staging: PathBuf,
    /// The partials of runtime archives, kept **between** install jobs (`archive::Cache`): a
    /// cancelled install leaves what arrived, and the next install of the same file continues it.
    pub downloads: PathBuf,
    pub logs: PathBuf,
    /// The documents a release feed keeps (the newest build of llama.cpp one check read), below
    /// the root. `engine_facts::feed::llama` names the file and writes it.
    pub feeds: PathBuf,
    pub socket: PathBuf,
}

impl ProductPaths {
    pub fn from_root(root: PathBuf) -> Self {
        // A root in the verbatim form (`\\?\C:\...`, what `canonicalize` answers on Windows)
        // would reach every runtime registered below it, and tools an engine starts cannot read it.
        let root = ordinary_path(root);
        Self {
            catalog: root.join("inference-brain.models.toml"),
            state: root.join("product-state.json"),
            credentials: root.join("credentials.json"),
            runtimes: root.join("runtimes"),
            models: root.join("models"),
            staging: root.join("staging"),
            downloads: root.join("downloads"),
            logs: root.join("logs"),
            feeds: root.join("feeds"),
            socket: root.join("control.sock"),
            root,
        }
    }
    /// The per-user data root and what is under it. A test never gets it
    /// (`refuse_in_test_process`): it builds `from_root` on a directory of its own.
    pub fn default_for_user() -> Result<Self, ProductError> {
        refuse_in_test_process(
            "product data directory (~/.local/share/inference-brain, Windows %LOCALAPPDATA%\\InferenceBrain)",
            "build `ProductPaths::from_root` on a directory of the test's own (`Tuning::data_root`, or `DesktopOptions::data_root` from another crate)",
        );
        let mut paths = Self::from_root(data_root_in(|name| std::env::var_os(name))?);
        paths.socket = crate::platform::paths::default_control_socket_path()
            .map_err(|error| ProductError::SocketPath(Cause::new(error)))?;
        Ok(paths)
    }
}

/// The folder the model files of a catalog are looked up in, as the product resolves it: the
/// settings' `model_dir` when that is an absolute path, and the `models` folder of the data root
/// for every other value — the folder the starter catalog writes, the folder a Hugging Face
/// download places its file in, and the folder a portable catalog's bare `models` stands for.
/// A front end shows this and the shell opens it, so the two never guess apart; a row's own file is
/// resolved below the directory the catalog sits in, which [`crate::product::catalog`] does per row.
#[must_use]
pub fn models_dir_of(paths: &ProductPaths, settings: &serde_json::Value) -> PathBuf {
    settings
        .get("model_dir")
        .and_then(serde_json::Value::as_str)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| paths.models.clone())
}

/// The data root of the user an environment describes: `inference-brain` below `$XDG_DATA_HOME`
/// (set and not empty), else below `$HOME/.local/share`; on Windows `InferenceBrain` below
/// `%LOCALAPPDATA%`, else below `%USERPROFILE%\AppData\Local`. Derived from `environment` alone,
/// so the rule is checked on any host and no test reads the real home.
///
/// # Errors
///
/// [`ProductError::NoDataDirectory`] when no variable names a place, and
/// [`ProductError::RelativeDataRoot`] when the place is not an absolute path.
pub(super) fn data_root_in<F>(environment: F) -> Result<PathBuf, ProductError>
where
    F: Fn(&str) -> Option<OsString>,
{
    #[cfg(windows)]
    let root = environment("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            environment("USERPROFILE").map(|path| PathBuf::from(path).join("AppData").join("Local"))
        })
        .ok_or(ProductError::NoDataDirectory)?
        .join("InferenceBrain");
    #[cfg(unix)]
    let root = environment("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            environment("HOME").map(|path| PathBuf::from(path).join(".local").join("share"))
        })
        .ok_or(ProductError::NoDataDirectory)?
        .join("inference-brain");
    if root.is_absolute() {
        Ok(root)
    } else {
        Err(ProductError::RelativeDataRoot { path: root })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::environment;
    use serde_json::json;

    #[test]
    fn every_path_lives_below_the_root_and_the_root_is_never_the_source_checkout() {
        let paths = ProductPaths::from_root(PathBuf::from(if cfg!(windows) {
            r"C:\Users\user\AppData\Local\InferenceBrain"
        } else {
            "/home/user/.local/share/inference-brain"
        }));

        for path in [
            &paths.catalog,
            &paths.state,
            &paths.credentials,
            &paths.runtimes,
            &paths.models,
            &paths.staging,
            &paths.logs,
            &paths.feeds,
            &paths.socket,
        ] {
            assert!(path.starts_with(&paths.root), "{}", path.display());
        }
        assert!(!paths.root.starts_with(env!("CARGO_MANIFEST_DIR")));
    }

    /// The download cache of the runtime archives is a folder of the data root, and **not** below
    /// the staging folder: an install job removes its staging directory, and the cache has to
    /// outlive it (`archive::Cache`).
    #[test]
    fn the_download_cache_is_below_the_root_and_not_below_staging() {
        let paths = ProductPaths::from_root(PathBuf::from(if cfg!(windows) {
            r"C:\Users\user\AppData\Local\InferenceBrain"
        } else {
            "/home/user/.local/share/inference-brain"
        }));

        assert_eq!(paths.downloads, paths.root.join("downloads"));
        assert!(paths.downloads.starts_with(&paths.root));
        assert!(
            !paths.downloads.starts_with(&paths.staging),
            "{}",
            paths.downloads.display()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_data_home_names_the_root_and_the_home_is_the_fallback() {
        assert_eq!(
            data_root_in(environment(&[
                ("XDG_DATA_HOME", "/xdg/data"),
                ("HOME", "/home/user"),
            ]))
            .unwrap(),
            PathBuf::from("/xdg/data/inference-brain")
        );
        for unset in [
            environment(&[("HOME", "/home/user")]),
            environment(&[("XDG_DATA_HOME", ""), ("HOME", "/home/user")]),
        ] {
            assert_eq!(
                data_root_in(unset).unwrap(),
                PathBuf::from("/home/user/.local/share/inference-brain")
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn no_variable_and_a_relative_place_are_refused() {
        assert!(matches!(
            data_root_in(environment(&[])),
            Err(ProductError::NoDataDirectory)
        ));
        assert!(matches!(
            data_root_in(environment(&[("XDG_DATA_HOME", "data")])),
            Err(ProductError::RelativeDataRoot { path }) if path == std::path::Path::new("data/inference-brain")
        ));
        assert!(matches!(
            data_root_in(environment(&[("HOME", "")])),
            Err(ProductError::RelativeDataRoot { .. })
        ));
    }

    #[cfg(windows)]
    #[test]
    fn the_local_app_data_names_the_root_and_the_profile_is_the_fallback() {
        assert_eq!(
            data_root_in(environment(&[
                ("LOCALAPPDATA", r"C:\Users\user\AppData\Local"),
                ("USERPROFILE", r"C:\Users\someone"),
            ]))
            .unwrap(),
            PathBuf::from(r"C:\Users\user\AppData\Local\InferenceBrain")
        );
        assert_eq!(
            data_root_in(environment(&[("USERPROFILE", r"C:\Users\user")])).unwrap(),
            PathBuf::from(r"C:\Users\user\AppData\Local\InferenceBrain")
        );
        assert!(matches!(
            data_root_in(environment(&[])),
            Err(ProductError::NoDataDirectory)
        ));
        assert!(matches!(
            data_root_in(environment(&[("LOCALAPPDATA", "AppData")])),
            Err(ProductError::RelativeDataRoot { .. })
        ));
    }

    #[test]
    fn the_models_folder_is_the_absolute_model_dir_or_the_data_roots_models_directory() {
        let paths = ProductPaths::from_root(PathBuf::from(if cfg!(windows) {
            r"C:\Users\user\AppData\Local\InferenceBrain"
        } else {
            "/home/user/.local/share/inference-brain"
        }));
        let absolute = if cfg!(windows) {
            r"D:\Models"
        } else {
            "/media/models"
        };
        assert_eq!(
            models_dir_of(&paths, &json!({"model_dir": absolute})),
            PathBuf::from(absolute)
        );
        for not_absolute in [
            json!({"model_dir": "models"}),
            json!({"model_dir": ""}),
            json!({"model_dir": 7}),
            json!({}),
            json!(null),
            json!("text"),
        ] {
            assert_eq!(
                models_dir_of(&paths, &not_absolute),
                paths.models,
                "{not_absolute}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "a test reached the person's real product data directory")]
    fn a_test_cannot_resolve_the_real_data_root() {
        let _ = ProductPaths::default_for_user();
    }
}
