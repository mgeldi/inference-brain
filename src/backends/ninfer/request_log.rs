//! Preparation of the NInfer request log: the telemetry directory and the JSONL file NInfer
//! writes its per-request records to. The file is opened through the directory descriptor and its
//! identity is pinned, so the launch can re-check it just before spawning.
//!
//! A log of an earlier run is reused and truncated, on every target: a restart, a lease resume and
//! a switch back start their server on the same file. Neither target follows a link at the log
//! (Unix with `O_NOFOLLOW` through the directory descriptor, elsewhere by opening the reparse
//! point itself and refusing it), and neither opens a file that has another link.

#[cfg(not(unix))]
use crate::platform::fs::{PrivateOpen, private_file};
#[cfg(unix)]
use crate::platform::{self, fs::EntryStat, fs::OpenAt};
#[cfg(unix)]
use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

const NINFER_REQUEST_LOG_FILE: &str = "ninfer-current.jsonl";

/// Why the request log could not be prepared, or no longer is what was prepared. The paths are
/// the telemetry directory (`directory`), the log file (`log`) and the model artifact.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RequestLogError {
    /// A filesystem call failed: `step` says which, `path` is what it acted on.
    #[error("{} {}{}: {source}", .step.action(), .path.display(), .step.qualifier())]
    Io {
        step: Step,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("refusing NInfer telemetry directory collision at {}", .directory.display())]
    DirectoryCollision { directory: PathBuf },
    #[cfg(unix)]
    #[error("NInfer telemetry directory path changed while opening {}", .directory.display())]
    DirectoryReplaced { directory: PathBuf },
    #[cfg(unix)]
    #[error("opened NInfer telemetry directory identity changed at {}", .directory.display())]
    OpenedDirectoryChanged { directory: PathBuf },
    #[cfg(unix)]
    #[error("NInfer telemetry directory path changed before spawn at {}", .directory.display())]
    DirectoryChangedBeforeSpawn { directory: PathBuf },
    #[cfg(unix)]
    #[error("refusing NInfer telemetry log collision at {}", .log.display())]
    LogCollision { log: PathBuf },
    #[error("refusing non-file NInfer telemetry log at {}", .log.display())]
    LogNotFile { log: PathBuf },
    #[cfg(unix)]
    #[error("NInfer telemetry log {} changed while opening it", .log.display())]
    LogChangedWhileOpening { log: PathBuf },
    #[cfg(unix)]
    #[error("refusing multiply-linked NInfer telemetry log at {}", .log.display())]
    LogMultiplyLinked { log: PathBuf },
    #[cfg(unix)]
    #[error("NInfer telemetry log {} appeared while creating it exclusively", .log.display())]
    LogAppeared { log: PathBuf },
    #[cfg(unix)]
    #[error("opened NInfer telemetry log identity changed before spawn at {}", .log.display())]
    OpenedLogChangedBeforeSpawn { log: PathBuf },
    #[error("NInfer telemetry log path changed before spawn at {}", .log.display())]
    LogChangedBeforeSpawn { log: PathBuf },
    #[error("refusing NInfer telemetry log {} because it is the model artifact", .log.display())]
    LogIsArtifact { log: PathBuf },
    #[error(
        "refusing NInfer telemetry log {} because it resolves to model artifact {}",
        .log.display(),
        .artifact.display()
    )]
    LogResolvesToArtifact { log: PathBuf, artifact: PathBuf },
    #[cfg(unix)]
    #[error(
        "refusing NInfer telemetry log {} because it is the same file as model artifact {}",
        .log.display(),
        .artifact.display()
    )]
    LogSameFileAsArtifact { log: PathBuf, artifact: PathBuf },
    #[cfg(unix)]
    #[error(
        "refusing NInfer telemetry log {} because its opened inode is the same file as model artifact {}",
        .log.display(),
        .artifact.display()
    )]
    OpenedLogIsArtifact { log: PathBuf, artifact: PathBuf },
}

/// The filesystem call of a [`RequestLogError::Io`], as the sentence that names it: the words
/// before the path and the words after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    CreateDirectory,
    InspectDirectory,
    InspectDirectoryAfterCreation,
    ResolveArtifact,
    ResolveLog,
    #[cfg(unix)]
    InspectOpenedDirectoryBeforeSpawn,
    #[cfg(unix)]
    InspectDirectoryBeforeSpawn,
    #[cfg(unix)]
    InspectOpenedLogBeforeSpawn,
    #[cfg(unix)]
    InspectLogThroughDirectoryBeforeSpawn,
    #[cfg(unix)]
    OpenDirectory,
    #[cfg(unix)]
    InspectOpenedDirectory,
    #[cfg(unix)]
    InspectDirectoryAfterOpening,
    #[cfg(unix)]
    InspectLog,
    #[cfg(unix)]
    InspectOpenedLog,
    TruncateLog,
    #[cfg(unix)]
    OpenLog,
    #[cfg(unix)]
    InspectArtifactBeforeSpawn,
    #[cfg(unix)]
    InspectArtifactAfterLeafChange,
    #[cfg(unix)]
    InspectArtifactBeforeTruncation,
    #[cfg(unix)]
    InspectArtifactBeforeSetup,
    #[cfg(unix)]
    InspectExistingLog,
    #[cfg(not(unix))]
    InspectLogBeforeSpawn,
    #[cfg(not(unix))]
    OpenPrivateLog,
}

impl Step {
    /// The words before the path.
    fn action(self) -> &'static str {
        match self {
            Self::CreateDirectory => "create NInfer telemetry directory",
            Self::InspectDirectory | Self::InspectDirectoryAfterCreation => {
                "inspect NInfer telemetry directory"
            }
            Self::ResolveArtifact => "resolve NInfer model artifact",
            Self::ResolveLog => "resolve existing NInfer telemetry log",
            #[cfg(unix)]
            Self::InspectOpenedDirectoryBeforeSpawn | Self::InspectOpenedDirectory => {
                "inspect opened NInfer telemetry directory"
            }
            #[cfg(unix)]
            Self::InspectDirectoryBeforeSpawn | Self::InspectDirectoryAfterOpening => {
                "inspect NInfer telemetry directory"
            }
            #[cfg(unix)]
            Self::InspectOpenedLogBeforeSpawn | Self::InspectOpenedLog => {
                "inspect opened NInfer telemetry log"
            }
            #[cfg(unix)]
            Self::InspectLogThroughDirectoryBeforeSpawn | Self::InspectLog => {
                "inspect NInfer telemetry log"
            }
            #[cfg(unix)]
            Self::OpenDirectory => "open NInfer telemetry directory",
            Self::TruncateLog => "truncate opened NInfer telemetry log",
            #[cfg(unix)]
            Self::OpenLog => "open NInfer telemetry log",
            #[cfg(unix)]
            Self::InspectArtifactBeforeSpawn
            | Self::InspectArtifactAfterLeafChange
            | Self::InspectArtifactBeforeTruncation
            | Self::InspectArtifactBeforeSetup => "inspect NInfer model artifact",
            #[cfg(unix)]
            Self::InspectExistingLog => "inspect existing NInfer telemetry log",
            #[cfg(not(unix))]
            Self::InspectLogBeforeSpawn => "inspect NInfer telemetry log",
            #[cfg(not(unix))]
            Self::OpenPrivateLog => "open NInfer telemetry log",
        }
    }

    /// The words after the path, with their leading space, or none.
    fn qualifier(self) -> &'static str {
        match self {
            Self::CreateDirectory
            | Self::InspectDirectory
            | Self::ResolveLog
            | Self::TruncateLog => "",
            Self::InspectDirectoryAfterCreation => " after creation",
            Self::ResolveArtifact => " before telemetry setup",
            #[cfg(unix)]
            Self::InspectOpenedDirectoryBeforeSpawn
            | Self::InspectDirectoryBeforeSpawn
            | Self::InspectOpenedLogBeforeSpawn
            | Self::InspectArtifactBeforeSpawn => " before spawn",
            #[cfg(unix)]
            Self::InspectLogThroughDirectoryBeforeSpawn => " through its directory before spawn",
            #[cfg(unix)]
            Self::OpenDirectory => " without following links",
            #[cfg(unix)]
            Self::InspectOpenedDirectory
            | Self::InspectLog
            | Self::InspectOpenedLog
            | Self::InspectExistingLog => "",
            #[cfg(unix)]
            Self::InspectDirectoryAfterOpening => " after opening it",
            #[cfg(unix)]
            Self::OpenLog => " relative to its directory without following links",
            #[cfg(unix)]
            Self::InspectArtifactAfterLeafChange => {
                " after the telemetry leaf changed while opening"
            }
            #[cfg(unix)]
            Self::InspectArtifactBeforeTruncation => " immediately before truncation",
            #[cfg(unix)]
            Self::InspectArtifactBeforeSetup => " before telemetry setup",
            #[cfg(not(unix))]
            Self::InspectLogBeforeSpawn => " before spawn",
            #[cfg(not(unix))]
            Self::OpenPrivateLog => " without following links",
        }
    }
}

/// `step` failed with `source` on `path`; the closure for `map_err`.
fn io_error(step: Step, path: &Path) -> impl FnOnce(std::io::Error) -> RequestLogError {
    move |source| RequestLogError::Io {
        step,
        path: path.to_path_buf(),
        source,
    }
}

#[derive(Debug)]
pub(crate) struct PreparedNinferRequestLog {
    path: PathBuf,
    artifact_path: PathBuf,
    #[cfg(unix)]
    telemetry_dir_path: PathBuf,
    #[cfg(unix)]
    telemetry_dir: File,
    #[cfg(unix)]
    file: File,
    #[cfg(unix)]
    telemetry_dir_identity: UnixFileIdentity,
    #[cfg(unix)]
    file_identity: UnixFileIdentity,
    #[cfg(not(unix))]
    _file: File,
}

impl PreparedNinferRequestLog {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(unix)]
    pub(crate) fn revalidate_at_spawn(&self) -> Result<(), RequestLogError> {
        use std::os::unix::fs::MetadataExt;

        let opened_directory_metadata = self.telemetry_dir.metadata().map_err(io_error(
            Step::InspectOpenedDirectoryBeforeSpawn,
            &self.telemetry_dir_path,
        ))?;
        if !opened_directory_metadata.is_dir()
            || UnixFileIdentity::from_metadata(&opened_directory_metadata)
                != self.telemetry_dir_identity
        {
            return Err(RequestLogError::OpenedDirectoryChanged {
                directory: self.telemetry_dir_path.clone(),
            });
        }

        let directory_path_metadata = fs::symlink_metadata(&self.telemetry_dir_path).map_err(
            io_error(Step::InspectDirectoryBeforeSpawn, &self.telemetry_dir_path),
        )?;
        if directory_path_metadata.file_type().is_symlink()
            || !directory_path_metadata.is_dir()
            || UnixFileIdentity::from_metadata(&directory_path_metadata)
                != self.telemetry_dir_identity
        {
            return Err(RequestLogError::DirectoryChangedBeforeSpawn {
                directory: self.telemetry_dir_path.clone(),
            });
        }

        let opened_file_metadata = self
            .file
            .metadata()
            .map_err(io_error(Step::InspectOpenedLogBeforeSpawn, &self.path))?;
        if !opened_file_metadata.is_file()
            || UnixFileIdentity::from_metadata(&opened_file_metadata) != self.file_identity
            || opened_file_metadata.nlink() != 1
        {
            return Err(RequestLogError::OpenedLogChangedBeforeSpawn {
                log: self.path.clone(),
            });
        }

        let leaf_stat = platform::fs::stat_nofollow_at(&self.telemetry_dir, leaf_name()).map_err(
            io_error(Step::InspectLogThroughDirectoryBeforeSpawn, &self.path),
        )?;
        if !leaf_stat.is_regular_file
            || UnixFileIdentity::from_stat(&leaf_stat) != self.file_identity
        {
            return Err(RequestLogError::LogChangedBeforeSpawn {
                log: self.path.clone(),
            });
        }

        ensure_opened_ninfer_log_is_not_artifact(
            self.file_identity,
            &self.artifact_path,
            &self.path,
            Step::InspectArtifactBeforeSpawn,
        )
    }

    #[cfg(not(unix))]
    pub(crate) fn revalidate_at_spawn(&self) -> Result<(), RequestLogError> {
        let metadata = fs::symlink_metadata(&self.path)
            .map_err(io_error(Step::InspectLogBeforeSpawn, &self.path))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(RequestLogError::LogChangedBeforeSpawn {
                log: self.path.clone(),
            });
        }
        ensure_ninfer_artifact_is_distinct(&self.artifact_path, &self.path)
    }
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UnixFileIdentity {
    device: u128,
    inode: u128,
}

#[cfg(unix)]
impl UnixFileIdentity {
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;

        Self {
            device: u128::from(metadata.dev()),
            inode: u128::from(metadata.ino()),
        }
    }

    fn from_stat(stat: &EntryStat) -> Self {
        Self {
            device: u128::from(stat.device),
            inode: u128::from(stat.inode),
        }
    }
}

pub(crate) fn prepare_ninfer_request_log(
    log_dir: &Path,
    artifact_path: &Path,
) -> Result<PreparedNinferRequestLog, RequestLogError> {
    #[cfg(unix)]
    {
        prepare_ninfer_request_log_unix(log_dir, artifact_path, || {})
    }

    #[cfg(not(unix))]
    {
        prepare_ninfer_request_log_non_unix(log_dir, artifact_path)
    }
}

#[cfg(all(test, unix))]
fn prepare_ninfer_request_log_with_test_hook<F>(
    log_dir: &Path,
    artifact_path: &Path,
    after_leaf_inspection: F,
) -> Result<PreparedNinferRequestLog, RequestLogError>
where
    F: FnOnce(),
{
    prepare_ninfer_request_log_unix(log_dir, artifact_path, after_leaf_inspection)
}

fn ensure_ninfer_telemetry_directory(log_dir: &Path) -> Result<PathBuf, RequestLogError> {
    let telemetry_dir = log_dir.join("telemetry");
    match fs::symlink_metadata(&telemetry_dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(RequestLogError::DirectoryCollision {
                    directory: telemetry_dir,
                });
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(&telemetry_dir)
                .map_err(io_error(Step::CreateDirectory, &telemetry_dir))?;
        }
        Err(error) => {
            return Err(io_error(Step::InspectDirectory, &telemetry_dir)(error));
        }
    }

    let telemetry_metadata = fs::symlink_metadata(&telemetry_dir).map_err(io_error(
        Step::InspectDirectoryAfterCreation,
        &telemetry_dir,
    ))?;
    if telemetry_metadata.file_type().is_symlink() || !telemetry_metadata.is_dir() {
        return Err(RequestLogError::DirectoryCollision {
            directory: telemetry_dir,
        });
    }

    Ok(telemetry_dir)
}

#[cfg(unix)]
fn prepare_ninfer_request_log_unix<F>(
    log_dir: &Path,
    artifact_path: &Path,
    after_leaf_inspection: F,
) -> Result<PreparedNinferRequestLog, RequestLogError>
where
    F: FnOnce(),
{
    let telemetry_dir_path = ensure_ninfer_telemetry_directory(log_dir)?;
    let (telemetry_dir, telemetry_dir_identity) = open_verified_directory(&telemetry_dir_path)?;
    let request_log = telemetry_dir_path.join(NINFER_REQUEST_LOG_FILE);
    ensure_ninfer_artifact_is_distinct(artifact_path, &request_log)?;
    let inspected_identity = inspect_leaf(&telemetry_dir, &request_log)?;

    after_leaf_inspection();
    let file =
        open_ninfer_request_log_at(&telemetry_dir, &request_log, inspected_identity.is_none())?;
    let file_identity = verify_opened_log(&file, inspected_identity, artifact_path, &request_log)?;
    // Re-read the artifact identity immediately before set_len. NInfer also
    // rejects an artifact/request-log collision after exec; keeping the opened
    // descriptor makes Inference Brain's own pre-spawn truncate fd-safe. Deliberate
    // same-UID mutation after the final identity checks, including after exec,
    // is outside Inference Brain's meaningful security boundary.
    ensure_opened_ninfer_log_is_not_artifact(
        file_identity,
        artifact_path,
        &request_log,
        Step::InspectArtifactBeforeTruncation,
    )?;
    file.set_len(0)
        .map_err(io_error(Step::TruncateLog, &request_log))?;

    Ok(PreparedNinferRequestLog {
        path: request_log,
        artifact_path: artifact_path.to_path_buf(),
        telemetry_dir_path,
        telemetry_dir,
        file,
        telemetry_dir_identity,
        file_identity,
    })
}

/// Opens the telemetry directory without following a symlink, and checks that the path still
/// names what was opened.
#[cfg(unix)]
fn open_verified_directory(
    telemetry_dir_path: &Path,
) -> Result<(fs::File, UnixFileIdentity), RequestLogError> {
    let telemetry_dir = platform::fs::open_dir_nofollow(telemetry_dir_path)
        .map_err(io_error(Step::OpenDirectory, telemetry_dir_path))?;
    let opened_directory_metadata = telemetry_dir
        .metadata()
        .map_err(io_error(Step::InspectOpenedDirectory, telemetry_dir_path))?;
    let directory_path_metadata = fs::symlink_metadata(telemetry_dir_path).map_err(io_error(
        Step::InspectDirectoryAfterOpening,
        telemetry_dir_path,
    ))?;
    if !opened_directory_metadata.is_dir()
        || directory_path_metadata.file_type().is_symlink()
        || !directory_path_metadata.is_dir()
        || UnixFileIdentity::from_metadata(&opened_directory_metadata)
            != UnixFileIdentity::from_metadata(&directory_path_metadata)
    {
        return Err(RequestLogError::DirectoryReplaced {
            directory: telemetry_dir_path.to_path_buf(),
        });
    }
    let identity = UnixFileIdentity::from_metadata(&opened_directory_metadata);
    Ok((telemetry_dir, identity))
}

/// The identity of the request log as it is now, if there is one; a log that is not a regular
/// file is a collision.
#[cfg(unix)]
fn inspect_leaf(
    telemetry_dir: &fs::File,
    request_log: &Path,
) -> Result<Option<UnixFileIdentity>, RequestLogError> {
    match platform::fs::stat_nofollow_at(telemetry_dir, leaf_name()) {
        Ok(stat) => {
            if !stat.is_regular_file {
                return Err(RequestLogError::LogCollision {
                    log: request_log.to_path_buf(),
                });
            }
            Ok(Some(UnixFileIdentity::from_stat(&stat)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(Step::InspectLog, request_log)(error)),
    }
}

/// Checks the opened log: a regular file, the one that was inspected, with a single link.
/// Returns its identity.
#[cfg(unix)]
fn verify_opened_log(
    file: &fs::File,
    inspected_identity: Option<UnixFileIdentity>,
    artifact_path: &Path,
    request_log: &Path,
) -> Result<UnixFileIdentity, RequestLogError> {
    use std::os::unix::fs::MetadataExt;

    let metadata = file
        .metadata()
        .map_err(io_error(Step::InspectOpenedLog, request_log))?;
    if !metadata.is_file() {
        return Err(RequestLogError::LogNotFile {
            log: request_log.to_path_buf(),
        });
    }
    let file_identity = UnixFileIdentity::from_metadata(&metadata);
    if let Some(inspected_identity) = inspected_identity
        && file_identity != inspected_identity
    {
        // Preserve the more specific artifact-collision diagnostic while still
        // rejecting every inode replacement before any destructive operation.
        ensure_opened_ninfer_log_is_not_artifact(
            file_identity,
            artifact_path,
            request_log,
            Step::InspectArtifactAfterLeafChange,
        )?;
        return Err(RequestLogError::LogChangedWhileOpening {
            log: request_log.to_path_buf(),
        });
    }
    if metadata.nlink() != 1 {
        return Err(RequestLogError::LogMultiplyLinked {
            log: request_log.to_path_buf(),
        });
    }
    Ok(file_identity)
}

#[cfg(unix)]
fn leaf_name() -> &'static OsStr {
    OsStr::new(NINFER_REQUEST_LOG_FILE)
}

#[cfg(unix)]
fn open_ninfer_request_log_at(
    telemetry_dir: &File,
    request_log: &Path,
    create_exclusively: bool,
) -> Result<File, RequestLogError> {
    let how = if create_exclusively {
        OpenAt::CreateNew
    } else {
        OpenAt::Write
    };
    platform::fs::open_nofollow_at(telemetry_dir, leaf_name(), how).map_err(|error| {
        if create_exclusively && error.kind() == std::io::ErrorKind::AlreadyExists {
            RequestLogError::LogAppeared {
                log: request_log.to_path_buf(),
            }
        } else {
            io_error(Step::OpenLog, request_log)(error)
        }
    })
}

#[cfg(unix)]
fn ensure_opened_ninfer_log_is_not_artifact(
    opened_log_identity: UnixFileIdentity,
    artifact_path: &Path,
    request_log: &Path,
    phase: Step,
) -> Result<(), RequestLogError> {
    let artifact_metadata = fs::metadata(artifact_path).map_err(io_error(phase, artifact_path))?;
    if UnixFileIdentity::from_metadata(&artifact_metadata) == opened_log_identity {
        return Err(RequestLogError::OpenedLogIsArtifact {
            log: request_log.to_path_buf(),
            artifact: artifact_path.to_path_buf(),
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn prepare_ninfer_request_log_non_unix(
    log_dir: &Path,
    artifact_path: &Path,
) -> Result<PreparedNinferRequestLog, RequestLogError> {
    let telemetry_dir = ensure_ninfer_telemetry_directory(log_dir)?;
    let request_log = telemetry_dir.join(NINFER_REQUEST_LOG_FILE);
    ensure_ninfer_artifact_is_distinct(artifact_path, &request_log)?;

    // The log of an earlier run is reused, as on Unix. The open never follows a link (it opens
    // a reparse point itself and refuses it), refuses a file that has another link, and leaves
    // the file to the current user.
    let file = private_file(&request_log, PrivateOpen::OpenOrCreate)
        .map_err(io_error(Step::OpenPrivateLog, &request_log))?;
    let metadata = file
        .metadata()
        .map_err(io_error(Step::OpenPrivateLog, &request_log))?;
    if !metadata.is_file() {
        return Err(RequestLogError::LogNotFile { log: request_log });
    }
    // Checked again on what was opened and before it is truncated, as on Unix: the log must not
    // have become the model artifact since the first look.
    ensure_ninfer_artifact_is_distinct(artifact_path, &request_log)?;
    file.set_len(0)
        .map_err(io_error(Step::TruncateLog, &request_log))?;

    Ok(PreparedNinferRequestLog {
        path: request_log,
        artifact_path: artifact_path.to_path_buf(),
        _file: file,
    })
}

fn ensure_ninfer_artifact_is_distinct(
    artifact_path: &Path,
    request_log: &Path,
) -> Result<(), RequestLogError> {
    if artifact_path == request_log {
        return Err(RequestLogError::LogIsArtifact {
            log: request_log.to_path_buf(),
        });
    }

    let canonical_artifact =
        fs::canonicalize(artifact_path).map_err(io_error(Step::ResolveArtifact, artifact_path))?;
    let canonical_request_log = match fs::canonicalize(request_log) {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(io_error(Step::ResolveLog, request_log)(error));
        }
    };
    if canonical_artifact == canonical_request_log {
        return Err(RequestLogError::LogResolvesToArtifact {
            log: request_log.to_path_buf(),
            artifact: artifact_path.to_path_buf(),
        });
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let artifact_metadata = fs::metadata(&canonical_artifact)
            .map_err(io_error(Step::InspectArtifactBeforeSetup, artifact_path))?;
        let request_log_metadata = fs::metadata(&canonical_request_log)
            .map_err(io_error(Step::InspectExistingLog, request_log))?;
        if artifact_metadata.dev() == request_log_metadata.dev()
            && artifact_metadata.ino() == request_log_metadata.ino()
        {
            return Err(RequestLogError::LogSameFileAsArtifact {
                log: request_log.to_path_buf(),
                artifact: artifact_path.to_path_buf(),
            });
        }
    }

    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    #[cfg(unix)]
    #[test]
    fn primary_telemetry_opened_file_identity_blocks_precheck_leaf_swap() {
        let temp = TempDir::new("supervisor");
        let log_dir = temp.join("state");
        let telemetry_dir = log_dir.join("telemetry");
        let request_log = telemetry_dir.join("ninfer-current.jsonl");
        let artifact = temp.join("model.ninfer");
        fs::create_dir_all(&telemetry_dir).unwrap();
        fs::write(&request_log, b"previous telemetry").unwrap();
        fs::write(&artifact, b"artifact bytes must survive").unwrap();

        // NInfer independently rejects a request-log path resolving to its
        // model artifact. This simulates a same-UID mutation anyway: Inference Brain's
        // own truncate must remain safe even if the leaf changes after its
        // dirfd-relative inspection and before the fd-relative open.
        let result = prepare_ninfer_request_log_with_test_hook(&log_dir, &artifact, || {
            fs::remove_file(&request_log).unwrap();
            fs::hard_link(&artifact, &request_log).unwrap();
        });

        let error = result.unwrap_err().to_string();
        assert!(error.contains("same file as model artifact"), "{error}");
        assert_eq!(fs::read(&artifact).unwrap(), b"artifact bytes must survive");
    }

    #[cfg(unix)]
    #[test]
    fn primary_telemetry_existing_leaf_swap_preserves_arbitrary_single_link_victim() {
        use std::os::unix::fs::MetadataExt;

        let temp = TempDir::new("supervisor");
        let log_dir = temp.join("state");
        let telemetry_dir = log_dir.join("telemetry");
        let request_log = telemetry_dir.join("ninfer-current.jsonl");
        let artifact = temp.join("model.ninfer");
        let victim = temp.join("single-link-victim.jsonl");
        fs::create_dir_all(&telemetry_dir).unwrap();
        fs::write(&request_log, b"previous telemetry").unwrap();
        fs::write(&artifact, b"model artifact").unwrap();
        fs::write(&victim, b"arbitrary victim must survive").unwrap();
        assert_eq!(fs::metadata(&victim).unwrap().nlink(), 1);

        let result = prepare_ninfer_request_log_with_test_hook(&log_dir, &artifact, || {
            fs::remove_file(&request_log).unwrap();
            crate::platform::fs::replace(&victim, &request_log).unwrap();
        });

        assert_eq!(
            fs::read(&request_log).unwrap(),
            b"arbitrary victim must survive",
            "a single-link file swapped in after inspection must not be truncated"
        );
        let error = result.unwrap_err().to_string();
        assert!(error.contains("changed while opening"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn primary_telemetry_absent_leaf_race_preserves_arbitrary_single_link_victim() {
        use std::os::unix::fs::MetadataExt;

        let temp = TempDir::new("supervisor");
        let log_dir = temp.join("state");
        let telemetry_dir = log_dir.join("telemetry");
        let request_log = telemetry_dir.join("ninfer-current.jsonl");
        let artifact = temp.join("model.ninfer");
        let victim = temp.join("single-link-victim.jsonl");
        fs::create_dir_all(&telemetry_dir).unwrap();
        fs::write(&artifact, b"model artifact").unwrap();
        fs::write(&victim, b"raced victim must survive").unwrap();
        assert_eq!(fs::metadata(&victim).unwrap().nlink(), 1);

        let result = prepare_ninfer_request_log_with_test_hook(&log_dir, &artifact, || {
            crate::platform::fs::replace(&victim, &request_log).unwrap();
        });

        assert_eq!(
            fs::read(&request_log).unwrap(),
            b"raced victim must survive",
            "exclusive creation must not open and truncate a raced insertion"
        );
        let error = result.unwrap_err().to_string();
        assert!(error.contains("appeared while creating"), "{error}");
    }

    #[test]
    fn error_text_is_unchanged() {
        let path = || PathBuf::from("/s/telemetry");
        let log = || PathBuf::from("/s/telemetry/ninfer-current.jsonl");
        let artifact = || PathBuf::from("/m/model.ninfer");
        let io = |step| RequestLogError::Io {
            step,
            path: path(),
            source: std::io::Error::other("denied"),
        };
        let cases = [
            (
                io(Step::CreateDirectory),
                "create NInfer telemetry directory /s/telemetry: denied",
            ),
            (
                io(Step::InspectDirectory),
                "inspect NInfer telemetry directory /s/telemetry: denied",
            ),
            (
                io(Step::InspectDirectoryAfterCreation),
                "inspect NInfer telemetry directory /s/telemetry after creation: denied",
            ),
            (
                io(Step::ResolveArtifact),
                "resolve NInfer model artifact /s/telemetry before telemetry setup: denied",
            ),
            (
                io(Step::ResolveLog),
                "resolve existing NInfer telemetry log /s/telemetry: denied",
            ),
            (
                io(Step::InspectOpenedDirectoryBeforeSpawn),
                "inspect opened NInfer telemetry directory /s/telemetry before spawn: denied",
            ),
            (
                io(Step::InspectDirectoryBeforeSpawn),
                "inspect NInfer telemetry directory /s/telemetry before spawn: denied",
            ),
            (
                io(Step::InspectOpenedLogBeforeSpawn),
                "inspect opened NInfer telemetry log /s/telemetry before spawn: denied",
            ),
            (
                io(Step::InspectLogThroughDirectoryBeforeSpawn),
                "inspect NInfer telemetry log /s/telemetry through its directory before spawn: denied",
            ),
            (
                io(Step::OpenDirectory),
                "open NInfer telemetry directory /s/telemetry without following links: denied",
            ),
            (
                io(Step::InspectOpenedDirectory),
                "inspect opened NInfer telemetry directory /s/telemetry: denied",
            ),
            (
                io(Step::InspectDirectoryAfterOpening),
                "inspect NInfer telemetry directory /s/telemetry after opening it: denied",
            ),
            (
                io(Step::InspectLog),
                "inspect NInfer telemetry log /s/telemetry: denied",
            ),
            (
                io(Step::InspectOpenedLog),
                "inspect opened NInfer telemetry log /s/telemetry: denied",
            ),
            (
                io(Step::TruncateLog),
                "truncate opened NInfer telemetry log /s/telemetry: denied",
            ),
            (
                io(Step::OpenLog),
                "open NInfer telemetry log /s/telemetry relative to its directory without following links: denied",
            ),
            (
                io(Step::InspectArtifactBeforeSpawn),
                "inspect NInfer model artifact /s/telemetry before spawn: denied",
            ),
            (
                io(Step::InspectArtifactAfterLeafChange),
                "inspect NInfer model artifact /s/telemetry after the telemetry leaf changed while opening: denied",
            ),
            (
                io(Step::InspectArtifactBeforeTruncation),
                "inspect NInfer model artifact /s/telemetry immediately before truncation: denied",
            ),
            (
                io(Step::InspectArtifactBeforeSetup),
                "inspect NInfer model artifact /s/telemetry before telemetry setup: denied",
            ),
            (
                io(Step::InspectExistingLog),
                "inspect existing NInfer telemetry log /s/telemetry: denied",
            ),
            (
                RequestLogError::DirectoryCollision { directory: path() },
                "refusing NInfer telemetry directory collision at /s/telemetry",
            ),
            (
                RequestLogError::DirectoryReplaced { directory: path() },
                "NInfer telemetry directory path changed while opening /s/telemetry",
            ),
            (
                RequestLogError::OpenedDirectoryChanged { directory: path() },
                "opened NInfer telemetry directory identity changed at /s/telemetry",
            ),
            (
                RequestLogError::DirectoryChangedBeforeSpawn { directory: path() },
                "NInfer telemetry directory path changed before spawn at /s/telemetry",
            ),
            (
                RequestLogError::LogCollision { log: log() },
                "refusing NInfer telemetry log collision at /s/telemetry/ninfer-current.jsonl",
            ),
            (
                RequestLogError::LogNotFile { log: log() },
                "refusing non-file NInfer telemetry log at /s/telemetry/ninfer-current.jsonl",
            ),
            (
                RequestLogError::LogChangedWhileOpening { log: log() },
                "NInfer telemetry log /s/telemetry/ninfer-current.jsonl changed while opening it",
            ),
            (
                RequestLogError::LogMultiplyLinked { log: log() },
                "refusing multiply-linked NInfer telemetry log at /s/telemetry/ninfer-current.jsonl",
            ),
            (
                RequestLogError::LogAppeared { log: log() },
                "NInfer telemetry log /s/telemetry/ninfer-current.jsonl appeared while creating it exclusively",
            ),
            (
                RequestLogError::OpenedLogChangedBeforeSpawn { log: log() },
                "opened NInfer telemetry log identity changed before spawn at /s/telemetry/ninfer-current.jsonl",
            ),
            (
                RequestLogError::LogChangedBeforeSpawn { log: log() },
                "NInfer telemetry log path changed before spawn at /s/telemetry/ninfer-current.jsonl",
            ),
            (
                RequestLogError::LogIsArtifact { log: log() },
                "refusing NInfer telemetry log /s/telemetry/ninfer-current.jsonl because it is the model artifact",
            ),
            (
                RequestLogError::LogResolvesToArtifact {
                    log: log(),
                    artifact: artifact(),
                },
                "refusing NInfer telemetry log /s/telemetry/ninfer-current.jsonl because it resolves to model artifact /m/model.ninfer",
            ),
            (
                RequestLogError::LogSameFileAsArtifact {
                    log: log(),
                    artifact: artifact(),
                },
                "refusing NInfer telemetry log /s/telemetry/ninfer-current.jsonl because it is the same file as model artifact /m/model.ninfer",
            ),
            (
                RequestLogError::OpenedLogIsArtifact {
                    log: log(),
                    artifact: artifact(),
                },
                "refusing NInfer telemetry log /s/telemetry/ninfer-current.jsonl because its opened inode is the same file as model artifact /m/model.ninfer",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }
}

/// The texts that only the non-unix build constructs, and the shared ones, as that build prints
/// them; the unix table is in `tests`.
#[cfg(all(test, not(unix)))]
mod non_unix_tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let path = || PathBuf::from("/s/telemetry");
        let log = || PathBuf::from("/s/telemetry/ninfer-current.jsonl");
        let io = |step| RequestLogError::Io {
            step,
            path: path(),
            source: std::io::Error::other("denied"),
        };
        let cases = [
            (
                io(Step::InspectLogBeforeSpawn),
                "inspect NInfer telemetry log /s/telemetry before spawn: denied",
            ),
            (
                io(Step::OpenPrivateLog),
                "open NInfer telemetry log /s/telemetry without following links: denied",
            ),
            (
                io(Step::TruncateLog),
                "truncate opened NInfer telemetry log /s/telemetry: denied",
            ),
            (
                io(Step::CreateDirectory),
                "create NInfer telemetry directory /s/telemetry: denied",
            ),
            (
                io(Step::ResolveArtifact),
                "resolve NInfer model artifact /s/telemetry before telemetry setup: denied",
            ),
            (
                RequestLogError::LogNotFile { log: log() },
                "refusing non-file NInfer telemetry log at /s/telemetry/ninfer-current.jsonl",
            ),
            (
                RequestLogError::LogChangedBeforeSpawn { log: log() },
                "NInfer telemetry log path changed before spawn at /s/telemetry/ninfer-current.jsonl",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }
}
