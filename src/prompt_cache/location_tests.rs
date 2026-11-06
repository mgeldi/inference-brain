//! Where the cache may live: the conversation archive never in memory, the staging root only in
//! memory, private to this user, and the durable directory beside it never in memory.
use super::staging::verify_stage_locations;
use super::{CacheError, DirectoryError, StagingError, validate_archive_directory};
use crate::testkit::{TempDir, target_dir};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const SHARED_MEMORY: &str = "/dev/shm";

/// A directory in memory, or `None` on a host with no writable `/dev/shm`: the tests that need
/// one have nothing to check there, and the reason is printed before they end.
fn in_memory(label: &str) -> Option<TempDir> {
    let base = Path::new(SHARED_MEMORY);
    let probe = match tempfile::Builder::new().prefix("probe-").tempdir_in(base) {
        Ok(probe) => probe,
        Err(error) => {
            crate::testkit::skip(&format!("{SHARED_MEMORY} is not writable here: {error}"));
            return None;
        }
    };
    drop(probe);
    Some(TempDir::new_in(base, label))
}

fn on_disk(label: &str) -> TempDir {
    TempDir::new_in(&target_dir(), label)
}

/// `dir` as a staging root has to be: mode 0700 (a temporary directory has whatever the umask
/// leaves).
fn private(dir: TempDir) -> TempDir {
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

#[test]
fn the_conversation_archive_is_accepted_on_disk() {
    let archive = on_disk("archive-disk");

    validate_archive_directory(&archive.join("archive")).unwrap();
}

#[test]
fn the_conversation_archive_is_refused_in_memory() {
    let Some(memory) = in_memory("archive-memory") else {
        return;
    };

    let error = validate_archive_directory(&memory.join("archive")).unwrap_err();

    assert!(
        matches!(error, CacheError::Directory(DirectoryError::ArchiveOnRam)),
        "{error}"
    );
}

#[test]
fn a_private_directory_in_memory_is_a_staging_root_beside_a_durable_directory_on_disk() {
    let Some(root) = in_memory("stage-root").map(private) else {
        return;
    };
    let durable = on_disk("stage-durable");

    verify_stage_locations(root.path(), durable.path()).unwrap();
}

#[test]
fn a_staging_root_on_disk_is_refused() {
    let root = private(on_disk("stage-root-disk"));
    let durable = on_disk("stage-durable");

    let error = verify_stage_locations(root.path(), durable.path()).unwrap_err();

    assert!(
        matches!(error, CacheError::Staging(StagingError::RootNotTmpfs)),
        "{error}"
    );
}

#[test]
fn a_durable_directory_in_memory_is_refused() {
    let (Some(root), Some(durable)) = (
        in_memory("stage-root").map(private),
        in_memory("stage-durable"),
    ) else {
        return;
    };

    let error = verify_stage_locations(root.path(), durable.path()).unwrap_err();

    assert!(
        matches!(error, CacheError::Staging(StagingError::NeedsDiskCache)),
        "{error}"
    );
}

#[test]
fn a_staging_root_others_can_enter_is_refused_before_anything_else_is_asked() {
    let Some(root) = in_memory("stage-root-open") else {
        return;
    };
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let durable = on_disk("stage-durable");

    let error = verify_stage_locations(root.path(), durable.path()).unwrap_err();

    assert!(
        matches!(error, CacheError::Staging(StagingError::RootNotPrivate)),
        "{error}"
    );
}

#[test]
fn a_staging_root_that_is_not_a_directory_or_not_there_is_refused() {
    let Some(memory) = in_memory("stage-root-file") else {
        return;
    };
    let durable = on_disk("stage-durable");
    let file = memory.write("file", b"x");

    assert!(matches!(
        verify_stage_locations(&file, durable.path()).unwrap_err(),
        CacheError::Staging(StagingError::RootNotPrivate)
    ));
    assert!(matches!(
        verify_stage_locations(&memory.join("absent"), durable.path()).unwrap_err(),
        CacheError::Io(_)
    ));
}
