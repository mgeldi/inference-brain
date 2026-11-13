//! Installing the version a runtime is registered with again: the tested build replaces the one in
//! its folder (WIN-258).
//!
//! "Reinstall tested version" asks for the install of the very version the runtime runs, into the
//! very folder its registration names. The install refused that folder as one "a registered runtime
//! uses", in English and with the full path. A reinstall now stages the build as every install
//! does, and then swaps: the registered folder is moved aside, the staged one takes its place, and
//! the folder that was moved aside is removed (a removal that fails is a warning, not a failed
//! install). A publish that fails puts the old folder back. The folder of a **previous** revision is
//! still refused, because a rollback returns to it, and so is a reinstall while a model runs on the
//! runtime ([`ProductError::ReinstallWhileRunning`]): its program is in use. Start at
//! [`ProductService::reinstall_of`] and [`replace_version_root`].

use super::{CatalogBinding, ProductService, job_slug};
use crate::product::ProductError;
use crate::product::error::RemoveFailed;
use crate::product::jobs::JobHandle;
use crate::product::types::{InstallPlan, RuntimeRegistration, RuntimeRevision};
use crate::protocol::client::ControlClient;
use crate::protocol::status::StatusDto;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Whether two paths name the same directory, as written or once resolved.
fn same_directory(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .is_ok_and(|left| right.canonicalize().is_ok_and(|right| left == right))
}

impl ProductService {
    /// Whether the install of `plan` is a reinstall: its version folder is a real directory and is
    /// the folder the registration of `plan.id` names now. A model that runs on that runtime
    /// refuses it before anything is touched.
    pub(super) fn reinstall_of(
        &self,
        pin: &CatalogBinding,
        text: &str,
        plan: &InstallPlan,
    ) -> Result<bool, ProductError> {
        let version_root = self.inner.paths.runtimes.join(&plan.id).join(plan.folder());
        if !std::fs::symlink_metadata(&version_root).is_ok_and(|metadata| metadata.is_dir()) {
            return Ok(false);
        }
        let current = self.persisted_state()?.runtimes.into_iter().any(|runtime| {
            runtime.id == plan.id
                && runtime
                    .runtime_dir
                    .as_deref()
                    .is_some_and(|dir| same_directory(dir, &version_root))
        });
        if !current {
            return Ok(false);
        }
        if let Some(model) = self.model_running_on(pin, text, &plan.id) {
            return Err(ProductError::ReinstallWhileRunning {
                id: plan.id.clone(),
                model,
            });
        }
        Ok(true)
    }

    /// The model the daemon runs right now when its row runs on runtime `id`. No daemon, or a
    /// daemon that runs nothing, runs nothing on it.
    fn model_running_on(&self, pin: &CatalogBinding, text: &str, id: &str) -> Option<String> {
        let status = ControlClient::new(&self.inner.paths.socket)
            .get::<StatusDto>("/status", Duration::from_secs(2))
            .ok()?;
        status.pid?;
        let model = status.model?;
        self.models_on(pin, text, id)
            .contains(&model)
            .then_some(model)
    }
}

/// The revisions a reinstall keeps: the ones the runtime has, without one that names the folder the
/// reinstall replaces (a rollback to the same folder would return to nothing else).
pub(super) fn revisions_after_reinstall(
    existing: Option<&RuntimeRegistration>,
    version_root: &Path,
) -> Vec<RuntimeRevision> {
    existing
        .map(|runtime| runtime.previous.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|revision| {
            revision
                .runtime_dir
                .as_deref()
                .is_none_or(|dir| !same_directory(dir, version_root))
        })
        .collect()
}

/// Where the registered folder waits while the staged one takes its place: beside it, named for
/// the job, so two jobs never share it and the runtime's folder stays the only parent.
fn aside_of(version_root: &Path, job: &JobHandle) -> PathBuf {
    let name = version_root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    version_root.with_file_name(format!(".{name}.replaced-{}", job_slug(job.id())))
}

/// Swaps the staged `payload` into `version_root`: the folder there is moved aside, the payload
/// moved in, and the old folder removed. A move in that fails puts the old folder back. The
/// warnings say what could not be removed.
pub(super) fn replace_version_root(
    payload: &Path,
    version_root: &Path,
    job: &JobHandle,
    publish: impl Fn(&Path, &Path, &JobHandle) -> Result<(), ProductError>,
) -> Result<Vec<String>, ProductError> {
    let aside = aside_of(version_root, job);
    publish(version_root, &aside, job)?;
    if let Err(error) = publish(payload, version_root, job) {
        // best effort: the old folder goes back where it was; a failure is said with the error
        let back = std::fs::rename(&aside, version_root);
        return Err(match back {
            Ok(()) => error,
            Err(source) => error.with_cleanup(Some(RemoveFailed {
                directory: aside,
                source,
            })),
        });
    }
    Ok(match std::fs::remove_dir_all(&aside) {
        Ok(()) => Vec::new(),
        Err(error) => vec![format!(
            "the replaced build was not removed from {}: {error}",
            aside.display()
        )],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::jobs::JobStore;
    use crate::testkit::TempDir;

    fn job(temp: &TempDir) -> JobHandle {
        JobStore::default().create("test", temp.join("job.log"))
    }

    fn moved(source: &Path, target: &Path, _: &JobHandle) -> Result<(), ProductError> {
        std::fs::rename(source, target).map_err(ProductError::Publish)
    }

    #[test]
    fn the_staged_build_takes_the_place_of_the_registered_one() {
        let temp = TempDir::new("reinstall-swap");
        let root = temp.join("runtimes/poly/1.0");
        let stage = temp.join("staging/poly-1.0");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("old.bin"), b"old").unwrap();
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(stage.join("new.bin"), b"new").unwrap();
        let job = job(&temp);

        let warnings = replace_version_root(&stage, &root, &job, moved).unwrap();

        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(root.join("new.bin").is_file());
        assert!(!root.join("old.bin").exists());
        assert!(!stage.exists());
        let left: Vec<_> = std::fs::read_dir(temp.join("runtimes/poly"))
            .unwrap()
            .collect();
        assert_eq!(left.len(), 1, "the replaced folder is gone");
    }

    #[test]
    fn the_window_words_a_refused_reinstall_itself_and_never_sees_the_path() {
        let running = ProductError::ReinstallWhileRunning {
            id: "polystrata".into(),
            model: "qwen".into(),
        };
        assert_eq!(
            running.job_result(),
            Some(serde_json::json!({"error_code": "runtime_running"}))
        );
        let kept = ProductError::VersionDirectoryInUse {
            path: PathBuf::from("runtimes/polystrata/0.1.45"),
        };
        assert_eq!(
            kept.job_result(),
            Some(serde_json::json!({"error_code": "version_folder_kept"}))
        );
    }

    #[test]
    fn a_failed_move_in_puts_the_old_build_back() {
        let temp = TempDir::new("reinstall-back");
        let root = temp.join("runtimes/poly/1.0");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("old.bin"), b"old").unwrap();
        let job = job(&temp);

        let missing = temp.join("staging/never-made");
        assert!(replace_version_root(&missing, &root, &job, moved).is_err());

        assert!(
            root.join("old.bin").is_file(),
            "the registered build is back"
        );
    }
}
