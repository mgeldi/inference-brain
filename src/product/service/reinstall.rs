//! Installing the version a runtime is registered with again: the tested build replaces the one in
//! its folder.
//!
//! "Reinstall tested version" asks for the install of the very version the runtime runs, into the
//! very folder its registration names. The install refused that folder as one "a registered runtime
//! uses", in English and with the full path. A reinstall now stages the build as every install
//! does, and then swaps: the registered folder is moved aside, the staged one takes its place, and
//! the folder that was moved aside is removed (a removal that fails is a warning, not a failed
//! install). A publish that fails puts the old folder back. The folder of a **previous** revision is
//! swapped the same way: the person asks for that version again, and its plan names other files than
//! the kept build was made from (the same files are taken back without a download). A reinstall while
//! a model runs on the runtime is refused ([`ProductError::ReinstallWhileRunning`]): its program is in use. A daemon that does not
//! answer in time may run one, so it refuses the reinstall too
//! ([`ProductError::ReinstallStateUnknown`]); only a daemon that is not there runs nothing.
//!
//! A swap is two renames, and the app can die between them (Defender holding the fresh build makes
//! the second one retry for seconds): the registration then names a folder that is gone while the
//! old build waits beside it as `.<version>.replaced-<job>`. The next install of that version puts
//! it back before anything else, and removes the leftovers of swaps that did finish
//! ([`recover_replaced`]). Start at [`ProductService::reinstall_of`] and [`replace_version_root`].

use super::runtime_actions::revisions_after_install;
use super::{CatalogBinding, ProductService, job_slug};
use crate::http_lite::HttpError;
use crate::product::ProductError;
use crate::product::error::RemoveFailed;
use crate::product::jobs::JobHandle;
use crate::product::types::{InstallPlan, RuntimeRegistration, RuntimeRevision};
use crate::protocol::client::ControlClient;
use crate::protocol::error::ClientError;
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
    /// Whether the install of `plan` replaces a folder of `plan.id`: its version folder is a real
    /// directory and the one the registration names now, or keeps for a roll back. A model that runs
    /// on the current folder refuses it before anything is touched; nothing runs on a kept one.
    pub(super) fn reinstall_of(
        &self,
        pin: &CatalogBinding,
        text: &str,
        plan: &InstallPlan,
    ) -> Result<bool, ProductError> {
        let version_root = self.inner.paths.runtimes.join(&plan.id).join(plan.folder());
        recover_replaced(&version_root);
        if !std::fs::symlink_metadata(&version_root).is_ok_and(|metadata| metadata.is_dir()) {
            return Ok(false);
        }
        let Some(runtime) = self.registration_of(&plan.id)? else {
            return Ok(false);
        };
        let is_root =
            |dir: Option<&Path>| dir.is_some_and(|dir| same_directory(dir, &version_root));
        if !is_root(runtime.runtime_dir.as_deref()) {
            let kept = |revision: &RuntimeRevision| is_root(revision.runtime_dir.as_deref());
            return Ok(runtime.previous.iter().any(kept));
        }
        if let Some(model) = self.model_running_on(pin, text, &plan.id)? {
            return Err(ProductError::ReinstallWhileRunning {
                id: plan.id.clone(),
                model,
            });
        }
        Ok(true)
    }

    /// The model the daemon runs right now when its row runs on runtime `id`. No daemon, or a
    /// daemon that runs nothing, runs nothing on it; a daemon that did not answer in time, or
    /// answered something else, may run one, and that is the refusal.
    fn model_running_on(
        &self,
        pin: &CatalogBinding,
        text: &str,
        id: &str,
    ) -> Result<Option<String>, ProductError> {
        let status = match ControlClient::new(&self.inner.paths.socket)
            .get::<StatusDto>("/status", Duration::from_secs(2))
        {
            Ok(status) => status,
            Err(error) if no_daemon(&error) => return Ok(None),
            Err(_) => return Err(ProductError::ReinstallStateUnknown { id: id.to_owned() }),
        };
        let (Some(_), Some(model)) = (status.pid, status.model) else {
            return Ok(None);
        };
        Ok(self
            .models_on(pin, text, id)
            .contains(&model)
            .then_some(model))
    }
}

/// Whether a failed read of the daemon's status means there is no daemon: nothing listens where its
/// socket is. A deadline, a broken answer or a refusal is a daemon that may run a model.
fn no_daemon(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Transport(HttpError::Connect(_) | HttpError::Refused(_))
    )
}

/// Puts back what a reinstall that died between its two renames left beside `version_root`: when
/// the folder is missing and a `.<name>.replaced-*` folder of it is there, the newest of those is
/// renamed back, so the registration names a folder again. The leftovers of swaps that finished
/// are removed. Best effort: what cannot be moved or removed stays for the next install to try.
pub(super) fn recover_replaced(version_root: &Path) {
    let (Some(parent), Some(name)) = (version_root.parent(), version_root.file_name()) else {
        return;
    };
    let prefix = format!(".{}.replaced-", name.to_string_lossy());
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let mut leftovers: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .map(|entry| entry.path())
        .collect();
    leftovers.sort();
    if std::fs::symlink_metadata(version_root).is_err()
        && let Some(back) = leftovers.pop()
        && std::fs::rename(&back, version_root).is_err()
    {
        return;
    }
    for stale in leftovers {
        // best effort: a leftover that cannot be removed now is tried again at the next install
        drop(std::fs::remove_dir_all(stale));
    }
}

/// The revisions a reinstall keeps: the ones any install keeps, without one that names the folder the
/// reinstall replaces (a rollback to the same folder would return to nothing else).
pub(super) fn revisions_after_reinstall(
    existing: Option<&RuntimeRegistration>,
    version_root: &Path,
) -> Vec<RuntimeRevision> {
    revisions_after_install(existing)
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

    /// The app died between the two renames of a swap. The registered folder is gone and
    /// the old build waits beside it; the next install puts it back. The leftover of a swap that
    /// finished is removed, and the registered folder is left as it is.
    #[test]
    fn a_swap_cut_between_its_renames_is_put_back_and_finished_leftovers_go() {
        let temp = TempDir::new("reinstall-recover");
        let root = temp.join("runtimes/poly/1.0");
        let aside = temp.join("runtimes/poly/.1.0.replaced-job-1");
        std::fs::create_dir_all(&aside).unwrap();
        std::fs::write(aside.join("old.bin"), b"old").unwrap();

        recover_replaced(&root);

        assert!(root.join("old.bin").is_file(), "the old build is back");
        assert!(!aside.exists());

        let finished = temp.join("runtimes/poly/.1.0.replaced-job-2");
        std::fs::create_dir_all(&finished).unwrap();
        recover_replaced(&root);
        assert!(!finished.exists(), "a finished swap's leftover goes");
        assert!(root.join("old.bin").is_file(), "the registered build stays");
    }

    /// A daemon that is not there runs nothing; one that did not answer in time may run a model.
    #[test]
    fn only_a_daemon_that_is_not_there_runs_nothing() {
        assert!(no_daemon(&ClientError::Transport(HttpError::Connect(
            "connect: no such file".into()
        ))));
        assert!(no_daemon(&ClientError::Transport(HttpError::Refused(
            "connect: refused".into()
        ))));
        assert!(!no_daemon(&ClientError::Transport(HttpError::Timeout)));
        assert!(!no_daemon(&ClientError::Transport(HttpError::Malformed(
            "no status line"
        ))));
        let unknown = ProductError::ReinstallStateUnknown { id: "poly".into() };
        assert!(unknown.to_string().contains("did not say"), "{unknown}");
        // The window says it in its own language, by its code.
        assert_eq!(
            unknown.job_result(),
            Some(serde_json::json!({"error_code": "runtime_state_unknown"}))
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
