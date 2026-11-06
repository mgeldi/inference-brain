//! The product's file operations, each returning a typed `StorageError`: creating the private
//! directory layout (`ensure_private_layout`), reading a state file that may not exist yet
//! (`read_or_empty`, `read_json_or`), writing one atomically and private to the user
//! (`write_private`, `write_json_atomic`, through `platform::fs::write_atomic`), and removing a
//! managed tree (`remove_managed_tree`). The last refuses a target that is the root itself or
//! lies outside it once both are canonicalised, so a path from a state file cannot delete anything
//! the product does not own.

use super::storage_error::StorageError;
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
    Ok(())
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
