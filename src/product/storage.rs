//! The product's file operations, each returning a typed `StorageError`: creating the private
//! directory layout (`ensure_private_layout`, which also clears what an ended process left in
//! staging: `sweep_abandoned_stages`), reading a state file that may not exist yet
//! (`read_or_empty`, `read_json_or`), writing one atomically and private to the user
//! (`write_private`, `write_json_atomic`, through `platform::fs::write_atomic`), and removing a
//! managed tree (`remove_managed_tree`). The last refuses a target that is the root itself or
//! lies outside it once both are canonicalised, so a path from a state file cannot delete anything
//! the product does not own.

use super::storage_error::StorageError;
use crate::units::Pid;
use std::ffi::OsStr;
use std::path::Path;

pub(super) fn ensure_private_layout(paths: &super::ProductPaths) -> Result<(), StorageError> {
    for directory in [
        &paths.root,
        &paths.runtimes,
        &paths.models,
        &paths.staging,
        &paths.logs,
    ] {
        crate::platform::fs::private_directory(directory).map_err(|source| {
            StorageError::PrivateDirectory {
                path: directory.clone(),
                source,
            }
        })?;
    }
    sweep_abandoned_stages(&paths.staging);
    Ok(())
}

/// Removes what an install or a fetch left in `staging` when its process ended before it could
/// (an app that was quit during a setup): a directory directly below it named after a job, ending
/// `-<unix ms>-<pid>-<n>` (the job ids of `jobs`), whose process no longer runs. This process and
/// any other the system still lists keep theirs, and nothing else in `staging` is the sweep's to
/// touch (the resumable parts of a download stand below `<owner>/<repo>`).
pub(super) fn sweep_abandoned_stages(staging: &Path) {
    sweep_stages_of_ended(staging, process_gone);
}

/// [`sweep_abandoned_stages`] with the question whether a process has ended named by the caller.
pub(super) fn sweep_stages_of_ended(staging: &Path, ended: impl Fn(Pid) -> bool) {
    let Ok(entries) = std::fs::read_dir(staging) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && job_pid(&entry.file_name()).is_some_and(&ended) {
            // best effort: a directory that stays is removed by the next sweep
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// The process of the job a staging directory is named after: the `<pid>` of a name that ends
/// `-<unix ms>-<pid>-<n>` after a part of its own.
fn job_pid(name: &OsStr) -> Option<Pid> {
    let mut parts = name.to_str()?.rsplitn(4, '-');
    parts.next()?.parse::<u64>().ok()?;
    let pid = parts.next()?.parse::<u32>().ok()?;
    let stamp = parts.next()?;
    let named = parts.next().is_some_and(|what| !what.is_empty());
    (named && stamp.len() >= 13 && stamp.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(Pid::from(pid))
}

/// Whether `pid` is another process than this one and the system lists no process by it.
fn process_gone(pid: Pid) -> bool {
    pid != Pid::from(std::process::id())
        && crate::platform::process::try_birth(pid)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

pub(super) fn read_or_empty(path: &Path) -> Result<String, StorageError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(source) => Err(StorageError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// A state file, replaced atomically and private to the user (the directories it needs are
/// created private too).
pub(super) fn write_private(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    crate::platform::fs::write_atomic(path, bytes, crate::platform::fs::Mode::Private).map_err(
        |source| StorageError::Write {
            path: path.to_path_buf(),
            source,
        },
    )
}

/// The catalog of a user, rewritten where it lives: through a symlink to the file it points at (a
/// catalog kept in a dotfiles checkout stays a link), keeping the mode its owner gave it. A file
/// that is not there yet is made private, as every file of the product is.
pub(super) fn write_catalog(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let target = crate::platform::fs::resolve_symlink(path);
    let kept = std::fs::metadata(&target)
        .ok()
        .map(|found| found.permissions());
    crate::platform::fs::write_atomic_guarded(
        &target,
        bytes,
        crate::platform::fs::Mode::Private,
        |staged| match &kept {
            Some(permissions) => std::fs::set_permissions(staged, permissions.clone()),
            None => Ok(()),
        },
    )
    .map_err(|source| StorageError::Write {
        path: target.clone(),
        source,
    })
}

/// Makes the catalog file `path` with `bytes` when no file is there: private, atomic, and never
/// over a file that appears in the meantime (another front end, the command line). `false` when
/// one was there first, which is not a failure.
pub(super) fn write_catalog_new(path: &Path, bytes: &[u8]) -> Result<bool, StorageError> {
    let target = crate::platform::fs::resolve_symlink(path);
    match crate::platform::fs::write_new_guarded(
        &target,
        bytes,
        crate::platform::fs::Mode::Private,
        |_| Ok(()),
    ) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(source) => Err(StorageError::Write {
            path: target,
            source,
        }),
    }
}

pub(super) fn write_json_atomic<T: serde::Serialize>(
    path: &Path,
    value: &T,
) -> Result<(), StorageError> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(StorageError::Serialize)?;
    bytes.push(b'\n');
    write_private(path, &bytes)
}

pub(super) fn read_json_or<T: serde::de::DeserializeOwned + Default>(
    path: &Path,
) -> Result<T, StorageError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| StorageError::Parse {
            path: path.to_path_buf(),
            source,
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(source) => Err(StorageError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

pub(super) fn remove_managed_tree(root: &Path, target: &Path) -> Result<(), StorageError> {
    let root = root
        .canonicalize()
        .map_err(|source| StorageError::ResolveRoot {
            path: root.to_path_buf(),
            source,
        })?;
    let target = target
        .canonicalize()
        .map_err(|source| StorageError::ResolveTarget {
            path: target.to_path_buf(),
            source,
        })?;
    if target == root || !target.starts_with(&root) {
        return Err(StorageError::OutsideManagedRoot);
    }
    let metadata = std::fs::symlink_metadata(&target).map_err(|source| StorageError::Inspect {
        path: target.clone(),
        source,
    })?;
    if metadata.is_dir() {
        std::fs::remove_dir_all(&target)
    } else {
        std::fs::remove_file(&target)
    }
    .map_err(|source| StorageError::Remove {
        path: target,
        source,
    })
}
