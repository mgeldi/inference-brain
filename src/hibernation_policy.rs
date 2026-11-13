//! Opt-in, machine-local hibernation preferences. No catalog or model paths.

use crate::platform::fs::{Mode, write_atomic_guarded};
use std::fs;
use std::path::{Path, PathBuf};

mod legacy;
pub(crate) use legacy::{adopt_legacy, legacy_policy_path};

pub(crate) const GIB_BYTES: u64 = 1024 * 1024 * 1024;

/// Why the preferences are not valid, or could not be read or written.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PolicyError {
    #[error("Idle minutes must be a positive number that fits a duration")]
    IdleMinutes,
    #[error("Saved conversations must be at least one")]
    Contexts,
    #[error("Cache size must be greater than zero")]
    CacheSize,
    #[error("read {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{}: {source}", .path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("{}: hibernation preferences must be a regular file", .path.display())]
    NotRegular { path: PathBuf },
    #[error("inspect {}: {source}", .path.display())]
    Inspect {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Hibernation preferences need a directory, not a link")]
    ParentNotDirectory,
    #[error("Hibernation preferences need a file name")]
    NoFileName,
    #[error(transparent)]
    Serialize(serde_json::Error),
    #[error("write hibernation preferences {}: {source}", .path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UnsupportedBackendPolicy {
    #[default]
    Unload,
    KeepLoaded,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct HibernationPolicy {
    pub enabled: bool,
    pub idle_minutes: u64,
    pub max_contexts: usize,
    pub max_cache_bytes: u64,
    pub unsupported_backend: UnsupportedBackendPolicy,
}

impl Default for HibernationPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_minutes: 10,
            max_contexts: 4,
            max_cache_bytes: 64 * GIB_BYTES,
            unsupported_backend: UnsupportedBackendPolicy::Unload,
        }
    }
}

impl HibernationPolicy {
    pub(crate) fn validate(&self) -> Result<(), PolicyError> {
        if self.idle_minutes == 0 || self.idle_minutes.checked_mul(60).is_none() {
            return Err(PolicyError::IdleMinutes);
        }
        if self.max_contexts == 0 {
            return Err(PolicyError::Contexts);
        }
        if self.max_cache_bytes == 0 {
            return Err(PolicyError::CacheSize);
        }
        Ok(())
    }

    pub(crate) fn load(path: &Path) -> Result<Self, PolicyError> {
        if !regular_or_missing(path)? {
            return Ok(Self::default());
        }
        let bytes = fs::read(path).map_err(|source| PolicyError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let policy: Self = serde_json::from_slice(&bytes).map_err(|source| PolicyError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
        policy.validate()?;
        Ok(policy)
    }

    /// Publish a validated private sibling file. Failed writes leave the old policy intact.
    pub(crate) fn save(&self, path: &Path) -> Result<(), PolicyError> {
        self.validate()?;
        regular_or_missing(path)?;
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        // A directory made for the file is a real one; one that is there already must be too.
        match fs::symlink_metadata(parent) {
            Ok(metadata) if !metadata.is_dir() => {
                return Err(PolicyError::ParentNotDirectory);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(PolicyError::Inspect {
                    path: parent.to_path_buf(),
                    source,
                });
            }
        }
        if path.file_name().is_none() {
            return Err(PolicyError::NoFileName);
        }
        let mut bytes = serde_json::to_vec_pretty(self).map_err(PolicyError::Serialize)?;
        bytes.push(b'\n');
        // Inspect again immediately before publication; a symlink is never followed.
        let unchanged = |_: &Path| {
            regular_or_missing(path)
                .map(|_| ())
                .map_err(std::io::Error::other)
        };
        write_atomic_guarded(path, &bytes, Mode::Private, unchanged).map_err(|source| {
            PolicyError::Write {
                path: path.to_path_buf(),
                source,
            }
        })
    }
}

/// An explicit file override is useful for isolated daemons and private settings fixtures.
pub(crate) fn default_policy_path() -> PathBuf {
    default_policy_path_in(std::env::var_os("INFERENCE_BRAIN_HIBERNATION_FILE"))
}

/// The policy file `policy_file` names, if it is set and not empty; `None` resolves the file of
/// the person's own configuration directory, which a test process is refused: it is the hibernation
/// preferences of the live session.
pub(crate) fn default_policy_path_in(policy_file: Option<std::ffi::OsString>) -> PathBuf {
    let named = policy_file.filter(|path| !path.is_empty());
    if named.is_none() {
        crate::platform::paths::refuse_in_test_process(
            "hibernation policy file (hibernation.json beside app.toml)",
            "set INFERENCE_BRAIN_HIBERNATION_FILE to a file in a directory of the test's own",
        );
    }
    if let Some(path) = named {
        return PathBuf::from(path);
    }
    beside_app_toml(&crate::platform::paths::app_config_path())
}

/// The policy file sits beside `app.toml` on every platform, so a Windows session without `HOME`
/// gets a per-user absolute path instead of one under the daemon's working directory.
fn beside_app_toml(app_toml: &Path) -> PathBuf {
    app_toml.with_file_name("hibernation.json")
}

fn regular_or_missing(path: &Path) -> Result<bool, PolicyError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(PolicyError::NotRegular {
            path: path.to_path_buf(),
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(PolicyError::Inspect {
            path: path.to_path_buf(),
            source,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn opt_in_defaults_match_the_user_policy() {
        let policy = HibernationPolicy::default();
        assert!(!policy.enabled);
        assert_eq!(policy.idle_minutes, 10);
        assert_eq!(policy.max_contexts, 4);
        assert_eq!(policy.max_cache_bytes, 64 * GIB_BYTES);
        assert_eq!(policy.unsupported_backend, UnsupportedBackendPolicy::Unload);
        assert!(policy.validate().is_ok());
    }

    #[test]
    fn rejects_zero_limits_and_overflowing_idle_duration() {
        for policy in [
            HibernationPolicy {
                idle_minutes: 0,
                ..HibernationPolicy::default()
            },
            HibernationPolicy {
                idle_minutes: u64::MAX,
                ..HibernationPolicy::default()
            },
            HibernationPolicy {
                max_contexts: 0,
                ..HibernationPolicy::default()
            },
            HibernationPolicy {
                max_cache_bytes: 0,
                ..HibernationPolicy::default()
            },
        ] {
            assert!(policy.validate().is_err(), "{policy:?}");
        }
    }

    #[test]
    fn custom_positive_limits_and_json_round_trip() {
        let policy = HibernationPolicy {
            enabled: true,
            idle_minutes: 37,
            max_contexts: 11,
            max_cache_bytes: 123 * GIB_BYTES,
            unsupported_backend: UnsupportedBackendPolicy::KeepLoaded,
        };
        policy.validate().unwrap();
        let json = serde_json::to_value(&policy).unwrap();
        assert_eq!(json["unsupported_backend"], "keep_loaded");
        assert_eq!(
            serde_json::from_value::<HibernationPolicy>(json).unwrap(),
            policy
        );
        assert!(serde_json::from_str::<HibernationPolicy>("{\"unknown\":true}").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn missing_preferences_are_disabled_and_changes_are_private_atomic_replacements() {
        let temp = TempDir::new("hibernation-roundtrip");
        let path = temp.join("settings/hibernation.json");
        assert_eq!(
            HibernationPolicy::load(&path).unwrap(),
            HibernationPolicy::default()
        );
        let changed = HibernationPolicy {
            enabled: true,
            idle_minutes: 23,
            max_contexts: 7,
            max_cache_bytes: 9 * GIB_BYTES,
            ..HibernationPolicy::default()
        };
        changed.save(&path).unwrap();
        assert_eq!(HibernationPolicy::load(&path).unwrap(), changed);
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let before = std::fs::metadata(&path).unwrap();
        HibernationPolicy::default().save(&path).unwrap();
        use std::os::unix::fs::MetadataExt;
        assert_ne!(before.ino(), std::fs::metadata(&path).unwrap().ino());
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn invalid_or_malformed_preferences_do_not_overwrite_the_existing_file() {
        let temp = TempDir::new("hibernation-invalid");
        let path = temp.join("hibernation.json");
        HibernationPolicy::default().save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let invalid = HibernationPolicy {
            max_contexts: 0,
            ..HibernationPolicy::default()
        };
        assert!(invalid.save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::write(&path, "{\"idle_minutes\":0}").unwrap();
        assert!(HibernationPolicy::load(&path).is_err());
        std::fs::write(&path, "garbage").unwrap();
        assert!(HibernationPolicy::load(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_and_directory_preferences_are_refused_without_touching_targets() {
        let temp = TempDir::new("hibernation-links");
        let target = temp.join("unrelated");
        std::fs::write(&target, "leave alone").unwrap();
        let path = temp.join("hibernation.json");
        symlink(&target, &path).unwrap();
        assert!(HibernationPolicy::load(&path).is_err());
        assert!(HibernationPolicy::default().save(&path).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "leave alone");
        assert!(HibernationPolicy::default().save(temp.path()).is_err());
    }

    #[test]
    fn error_text_is_unchanged() {
        let path = || PathBuf::from("/c/hibernation.json");
        let io = || std::io::Error::other("denied");
        let json_error = serde_json::from_str::<HibernationPolicy>("{").unwrap_err();
        let json_text = json_error.to_string();
        let serialize_error = serde_json::from_str::<HibernationPolicy>("[").unwrap_err();
        let serialize_text = serialize_error.to_string();
        let cases = [
            (
                PolicyError::IdleMinutes,
                "Idle minutes must be a positive number that fits a duration".to_owned(),
            ),
            (
                PolicyError::Contexts,
                "Saved conversations must be at least one".to_owned(),
            ),
            (
                PolicyError::CacheSize,
                "Cache size must be greater than zero".to_owned(),
            ),
            (
                PolicyError::Read {
                    path: path(),
                    source: io(),
                },
                "read /c/hibernation.json: denied".to_owned(),
            ),
            (
                PolicyError::Parse {
                    path: path(),
                    source: json_error,
                },
                format!("/c/hibernation.json: {json_text}"),
            ),
            (
                PolicyError::NotRegular { path: path() },
                "/c/hibernation.json: hibernation preferences must be a regular file".to_owned(),
            ),
            (
                PolicyError::Inspect {
                    path: path(),
                    source: io(),
                },
                "inspect /c/hibernation.json: denied".to_owned(),
            ),
            (
                PolicyError::ParentNotDirectory,
                "Hibernation preferences need a directory, not a link".to_owned(),
            ),
            (
                PolicyError::NoFileName,
                "Hibernation preferences need a file name".to_owned(),
            ),
            (PolicyError::Serialize(serialize_error), serialize_text),
            (
                PolicyError::Write {
                    path: path(),
                    source: io(),
                },
                "write hibernation preferences /c/hibernation.json: denied".to_owned(),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    #[should_panic(expected = "a test reached the person's real hibernation policy file")]
    fn a_test_process_is_refused_the_persons_own_policy_file() {
        default_policy_path_in(None);
    }

    #[test]
    fn the_default_policy_file_sits_beside_app_toml() {
        let dir = PathBuf::from("config-home").join("inference-brain");
        assert_eq!(
            beside_app_toml(&dir.join("app.toml")),
            dir.join("hibernation.json")
        );
    }

    #[test]
    fn a_policy_file_named_by_the_test_is_the_default_policy_file() {
        let named = PathBuf::from("/tmp/inference-brain-test-hibernation.json");
        assert_eq!(
            default_policy_path_in(Some(std::ffi::OsString::from(&named))),
            named
        );
    }
}
