//! The last-model file: the model a restarted daemon loads first, and the launch request
//! that decides between it and the catalog default. Beside it, the mark of a model the owner
//! unloaded on purpose (see `unloaded`), which the idle daemon's resume respects.

use crate::config::Config;
use crate::launch::LaunchRequest;
use crate::platform::fs::{Mode, write_atomic};
use crate::telemetry::EventKind;
use std::fs;
use std::path::{Path, PathBuf};

mod unloaded;
pub(crate) use unloaded::{UnloadMark, clear_unloaded, is_held, is_unloaded, mark_unloaded};

/// Why the model could not be remembered.
#[derive(Debug, thiserror::Error)]
#[error("write remembered model {}: {source}", .path.display())]
pub(crate) struct RememberError {
    path: PathBuf,
    #[source]
    source: std::io::Error,
}

pub(crate) fn initial_launch_request(
    config: &Config,
    last_model_file: Option<&Path>,
) -> (LaunchRequest, EventKind) {
    if let Some(model) = last_model_file
        .and_then(read_last_model)
        .filter(|model| config.model(model).is_some())
    {
        return (
            LaunchRequest {
                model,
                preset: config.settings.default_preset.clone(),
                port: Some(config.settings.default_port),
                extra_args: Vec::new(),
            },
            EventKind::LastModelStarted,
        );
    }
    (
        LaunchRequest {
            model: config.settings.default_model.clone(),
            preset: config.settings.default_preset.clone(),
            port: Some(config.settings.default_port),
            extra_args: Vec::new(),
        },
        EventKind::DefaultStarted,
    )
}

fn read_last_model(path: &Path) -> Option<String> {
    let contents = fs::read_to_string(path).ok()?;
    let model = contents.lines().next()?.trim();
    (!model.is_empty()).then(|| model.to_string())
}

/// The model is written whole or not at all, and only the user can read it.
pub(crate) fn remember_last_model(path: &Path, model: &str) -> Result<(), RememberError> {
    write_atomic(path, format!("{model}\n").as_bytes(), Mode::Private).map_err(|source| {
        RememberError {
            path: path.to_path_buf(),
            source,
        }
    })
}

/// Whether the file names a model `config` no longer has: a removed row is not the model
/// a restart, or the window's Start, offers.
pub(crate) fn names_a_gone_model(path: &Path, config: &Config) -> bool {
    read_last_model(path).is_some_and(|model| config.model(&model).is_none())
}

/// Removes the file so a restart loads the catalog default. An absent file is the goal reached.
pub(crate) fn forget_last_model(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(all(test, unix))]
mod write_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;
    use crate::testkit::TempDir;

    #[test]
    fn error_text_is_unchanged() {
        let error = RememberError {
            path: "/state/last-model".into(),
            source: std::io::Error::other("denied"),
        };

        assert_eq!(
            error.to_string(),
            "write remembered model /state/last-model: denied"
        );
    }

    #[test]
    fn initial_launch_request_uses_remembered_model_when_valid() {
        let temp = TempDir::new("daemon");
        let config =
            config::parse_config(include_str!("../tests/fixtures/supervisor-catalog.toml"))
                .unwrap();
        let last_model = temp.join("last-model");
        fs::write(&last_model, "dense-test\n").unwrap();

        let (request, event) = initial_launch_request(&config, Some(&last_model));

        assert_eq!(request.model, "dense-test");
        assert_eq!(request.preset, config.settings.default_preset);
        assert_eq!(request.port, Some(config.settings.default_port));
        assert_eq!(event, EventKind::LastModelStarted);
    }

    #[test]
    fn initial_launch_request_ignores_unknown_remembered_model() {
        let temp = TempDir::new("daemon");
        let config =
            config::parse_config(include_str!("../tests/fixtures/supervisor-catalog.toml"))
                .unwrap();
        let last_model = temp.join("last-model");
        fs::write(&last_model, "not-a-configured-brain\n").unwrap();

        let (request, event) = initial_launch_request(&config, Some(&last_model));

        assert_eq!(request.model, config.settings.default_model);
        assert_eq!(event, EventKind::DefaultStarted);
    }
}
