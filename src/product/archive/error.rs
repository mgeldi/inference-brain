//! Why a runtime could not be downloaded, verified, unpacked or checked. The `Display` text of
//! every variant is the message the installer produced before its errors were typed;
//! `archive::error::tests::error_text_is_unchanged` pins each one.
use super::{BuildError, InstallFault, MAX_ARCHIVE_BYTES};
use crate::product::Cancelled;
use crate::product::fetch::FetchError;
use crate::product::glibcxx::GlibcxxError;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ArchiveError {
    /// The job was cancelled.
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    /// A file operation whose text has always been the operating system's alone.
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("create staging directory: {0}")]
    CreateStaging(#[source] io::Error),
    #[error("Python environment did not create {}", path.display())]
    InterpreterMissing { path: PathBuf },
    #[error("install plan is not a release archive")]
    NotAnArchivePlan,
    #[error("install plan is not a Python environment")]
    NotAPythonPlan,
    /// The plan names a lock this release does not have, or one whose text is another one.
    #[error("this release has no package lock {id}")]
    LockUnknown { id: String },
    /// The interpreter is a Python the engine has no wheels for.
    #[error("Python {found} cannot run this engine; it needs Python {wanted}")]
    PythonVersion { found: String, wanted: String },
    /// A step of a Python install failed; `fault` is the cause its output states.
    #[error("{step} failed: {fault}")]
    PythonStep {
        step: PythonStep,
        fault: InstallFault,
    },
    #[error("the install log could not be opened: {source}")]
    OpenLog {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("install plan is missing a safe ID, version, or validation command")]
    PlanIncomplete,
    #[error("runtime downloads must use HTTPS")]
    NotHttps,
    #[error("runtime download requires a 64-digit SHA-256 checksum")]
    ChecksumShape,
    #[error("Python interpreter {} is unavailable", path.display())]
    PythonUnavailable { path: PathBuf },
    #[error("Python install plan needs exact-version, single-line package specifications")]
    PackageSpecs,
    #[error("SHA-256 mismatch: expected {expected}, received {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    /// The HTTP client could not be built.
    #[error(transparent)]
    HttpClient(reqwest::Error),
    #[error("download runtime: {0}")]
    Download(#[source] reqwest::Error),
    #[error("download returned HTTP {0}")]
    DownloadStatus(reqwest::StatusCode),
    #[error("runtime archive exceeds the {} GiB safety limit", MAX_ARCHIVE_BYTES / 1024 / 1024 / 1024)]
    ArchiveTooLarge,
    #[error("create runtime download: {0}")]
    CreateDownload(#[source] io::Error),
    #[error("read runtime download: {0}")]
    ReadDownload(#[source] io::Error),
    #[error("runtime archive exceeded the download safety limit")]
    DownloadLimit,
    #[error("open ZIP archive: {0}")]
    OpenZip(#[source] zip::result::ZipError),
    #[error("runtime archive contains too many entries")]
    TooManyEntries,
    /// An entry of a ZIP archive could not be read.
    #[error(transparent)]
    Zip(zip::result::ZipError),
    #[error("ZIP runtime archives cannot contain symbolic links: {name}")]
    ZipSymlink { name: String },
    #[error("read TAR entries: {0}")]
    ReadTarEntries(#[source] io::Error),
    #[error("runtime TAR symbolic link has no target")]
    TarLinkWithoutTarget,
    #[cfg(windows)]
    #[error("symbolic links in runtime TAR archives are not supported on Windows")]
    TarSymlinkOnWindows,
    #[error("runtime TAR contains a hard link or special file")]
    TarSpecialFile,
    #[error("runtime archive exceeds the extracted size safety limit")]
    ExtractedTooLarge,
    #[error("runtime archive contains an absolute path: {name}")]
    AbsolutePath { name: String },
    #[error("runtime archive contains a drive-letter path: {name}")]
    DriveLetterPath { name: String },
    #[error("runtime archive contains an unsafe path: {name}")]
    UnsafePath { name: String },
    #[error("runtime path must be relative and contain no traversal: {}", path.display())]
    PathNotRelative { path: PathBuf },
    #[error("runtime archive symbolic link {name} -> {target} leads outside the runtime")]
    SymlinkEscapes { name: String, target: String },
    #[error("runtime archive symbolic link {name} leads through too many links")]
    SymlinkLoop { name: String },
    #[error(
        "runtime archive entry {name} would be written through a symbolic link that leaves the runtime"
    )]
    EntryThroughLink { name: String },
    #[error("runtime archive entry {name} would replace a file or link that is already there")]
    EntryExists { name: String },
    #[error(
        "runtime archive entry {name} has a path too long to be checked against symbolic links"
    )]
    EntryPathTooLong { name: String },
    /// The file system would not say what is at `at`, so the entry cannot be shown to stay inside
    /// the runtime, and is refused.
    #[error("runtime archive entry {name} could not be checked against symbolic links ({}: {source})", at.display())]
    EntryUnchecked {
        name: String,
        at: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("install plan has more archives than an install takes")]
    TooManyParts,
    #[error("an archive of an install plan must be a ZIP or TAR archive, not a raw executable")]
    PartNotAnArchive,
    #[error("the archive is larger than the {bytes} bytes the release states")]
    PartLargerThanStated { bytes: u64 },
    /// One archive of several failed; `source` says how.
    #[error("archive {number} of {count} ({name}): {source}")]
    Part {
        number: usize,
        count: usize,
        name: String,
        #[source]
        source: Box<ArchiveError>,
    },
    /// A check run against the staged tree failed.
    #[error("check \"{label}\" failed: {source}")]
    CheckFailed {
        label: String,
        #[source]
        source: Box<ArchiveError>,
    },
    /// The host lacks something the install needs.
    #[error(transparent)]
    SystemRequirement(#[from] GlibcxxError),
    /// A build from source could not be made or judged.
    #[error(transparent)]
    Build(#[from] BuildError),
    #[error("runtime archive is missing executable {}", path.display())]
    MissingExecutable { path: PathBuf },
    #[error("runtime archive is missing required file {}", path.display())]
    MissingRequiredFile { path: PathBuf },
    #[error("run {}: {source}", name_of(program))]
    Run {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} stopped with {}", name_of(program), exit_words(status))]
    ExitedWithStatus {
        program: PathBuf,
        status: ExitStatus,
    },
    #[error("{} did not finish within {seconds} seconds", name_of(program))]
    DidNotFinish { program: PathBuf, seconds: u64 },
}

/// The step of a Python install, as the sentence that begins its failure names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PythonStep {
    /// `python -m venv`.
    Environment,
    /// `pip install` of the lock.
    Packages,
    /// The import that checks the installed engine.
    Check,
}

impl std::fmt::Display for PythonStep {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Environment => "Creating the Python environment",
            Self::Packages => "Installing the packages",
            Self::Check => "Checking the installed engine",
        })
    }
}

/// The file name of `program`: what a message says of a tool, without the folders it lives in.
fn name_of(program: &Path) -> String {
    program
        .file_name()
        .unwrap_or(program.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// How a process ended, in words: its exit code, or that a signal ended it.
fn exit_words(status: &ExitStatus) -> String {
    status
        .code()
        .map_or_else(|| "a signal".to_owned(), |code| format!("exit code {code}"))
}

impl ArchiveError {
    /// The stable code of the causes the window words in its own language (`engines.fault.*`), for
    /// the failures that have one; the job that carries it puts it in its `result` as `error_code`.
    pub(crate) fn fault_code(&self) -> Option<&'static str> {
        match self {
            Self::PythonStep { fault, .. } => Some(fault.code()),
            Self::PythonVersion { .. } => Some("python_unsupported"),
            Self::PythonUnavailable { .. } | Self::InterpreterMissing { .. } => {
                Some("python_missing")
            }
            Self::Build(error) => error.fault_code(),
            Self::Io(source)
            | Self::CreateStaging(source)
            | Self::CreateDownload(source)
            | Self::ReadDownload(source)
            | Self::OpenLog { source, .. }
                if source.kind() == io::ErrorKind::StorageFull =>
            {
                Some(InstallFault::DiskFull.code())
            }
            _ => None,
        }
    }
}

/// The words the installer has always used for the refusals of a download; the ones the rounds of a
/// transfer added (a transfer that gave up, a file that changed under it) are read as the download
/// that stopped early, with the engine's own words after it.
impl From<FetchError> for ArchiveError {
    fn from(error: FetchError) -> Self {
        match error {
            FetchError::Cancelled(cancelled) => Self::Cancelled(cancelled),
            FetchError::Io(source) => Self::Io(source),
            FetchError::OpenPart { source, .. } => Self::CreateDownload(source),
            FetchError::PartHeld { path } => {
                Self::CreateDownload(io::Error::other(FetchError::PartHeld { path }))
            }
            FetchError::Client(source) => Self::HttpClient(source),
            FetchError::Request(source) => Self::Download(source),
            FetchError::Status(status) => Self::DownloadStatus(status),
            FetchError::TooLarge { .. } => Self::ArchiveTooLarge,
            FetchError::LimitExceeded { .. } => Self::DownloadLimit,
            other => Self::ReadDownload(io::Error::other(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `reqwest` error that needs no network: a URL that does not parse.
    fn request_error() -> reqwest::Error {
        reqwest::blocking::Client::new()
            .get("http://[::1")
            .build()
            .unwrap_err()
    }

    fn exit_status(code: i32) -> ExitStatus {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            ExitStatus::from_raw(code << 8)
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            ExitStatus::from_raw(code.cast_unsigned())
        }
    }

    #[test]
    fn error_text_is_unchanged() {
        let io = || io::Error::other("denied");
        let path = || PathBuf::from("/runtimes/demo/tool");
        let name = || "top/../evil".to_owned();
        let request = request_error().to_string();
        let zip = || zip::result::ZipError::FileNotFound;
        let zip_text = zip().to_string();
        let status = exit_status(3);
        let cases = vec![
            (
                ArchiveError::Cancelled(Cancelled),
                "operation cancelled".to_owned(),
            ),
            (ArchiveError::Io(io()), "denied".to_owned()),
            (
                ArchiveError::CreateStaging(io()),
                "create staging directory: denied".to_owned(),
            ),
            (
                ArchiveError::InterpreterMissing { path: path() },
                "Python environment did not create /runtimes/demo/tool".to_owned(),
            ),
            (
                ArchiveError::NotAnArchivePlan,
                "install plan is not a release archive".to_owned(),
            ),
            (
                ArchiveError::NotAPythonPlan,
                "install plan is not a Python environment".to_owned(),
            ),
            (
                ArchiveError::LockUnknown {
                    id: "vllm-0.0.1-linux-x86_64".into(),
                },
                "this release has no package lock vllm-0.0.1-linux-x86_64".to_owned(),
            ),
            (
                ArchiveError::PythonVersion {
                    found: "3.14".into(),
                    wanted: "3.10 to 3.13".into(),
                },
                "Python 3.14 cannot run this engine; it needs Python 3.10 to 3.13".to_owned(),
            ),
            (
                ArchiveError::PythonStep {
                    step: PythonStep::Packages,
                    fault: InstallFault::PackageNotFound,
                },
                "Installing the packages failed: this version was not found in the package index"
                    .to_owned(),
            ),
            (
                ArchiveError::OpenLog {
                    path: path(),
                    source: io(),
                },
                "the install log could not be opened: denied".to_owned(),
            ),
            (
                ArchiveError::PlanIncomplete,
                "install plan is missing a safe ID, version, or validation command".to_owned(),
            ),
            (
                ArchiveError::NotHttps,
                "runtime downloads must use HTTPS".to_owned(),
            ),
            (
                ArchiveError::ChecksumShape,
                "runtime download requires a 64-digit SHA-256 checksum".to_owned(),
            ),
            (
                ArchiveError::PythonUnavailable { path: path() },
                "Python interpreter /runtimes/demo/tool is unavailable".to_owned(),
            ),
            (
                ArchiveError::PackageSpecs,
                "Python install plan needs exact-version, single-line package specifications"
                    .to_owned(),
            ),
            (
                ArchiveError::ChecksumMismatch {
                    expected: "aa".into(),
                    actual: "bb".into(),
                },
                "SHA-256 mismatch: expected aa, received bb".to_owned(),
            ),
            (ArchiveError::HttpClient(request_error()), request.clone()),
            (
                ArchiveError::Download(request_error()),
                format!("download runtime: {request}"),
            ),
            (
                ArchiveError::DownloadStatus(reqwest::StatusCode::NOT_FOUND),
                "download returned HTTP 404 Not Found".to_owned(),
            ),
            (
                ArchiveError::ArchiveTooLarge,
                "runtime archive exceeds the 2 GiB safety limit".to_owned(),
            ),
            (
                ArchiveError::CreateDownload(io()),
                "create runtime download: denied".to_owned(),
            ),
            (
                ArchiveError::ReadDownload(io()),
                "read runtime download: denied".to_owned(),
            ),
            (
                ArchiveError::DownloadLimit,
                "runtime archive exceeded the download safety limit".to_owned(),
            ),
            (
                ArchiveError::OpenZip(zip()),
                format!("open ZIP archive: {zip_text}"),
            ),
            (
                ArchiveError::TooManyEntries,
                "runtime archive contains too many entries".to_owned(),
            ),
            (ArchiveError::Zip(zip()), zip_text),
            (
                ArchiveError::ZipSymlink { name: name() },
                "ZIP runtime archives cannot contain symbolic links: top/../evil".to_owned(),
            ),
            (
                ArchiveError::ReadTarEntries(io()),
                "read TAR entries: denied".to_owned(),
            ),
            (
                ArchiveError::TarLinkWithoutTarget,
                "runtime TAR symbolic link has no target".to_owned(),
            ),
            (
                ArchiveError::TarSpecialFile,
                "runtime TAR contains a hard link or special file".to_owned(),
            ),
            (
                ArchiveError::ExtractedTooLarge,
                "runtime archive exceeds the extracted size safety limit".to_owned(),
            ),
            (
                ArchiveError::AbsolutePath { name: name() },
                "runtime archive contains an absolute path: top/../evil".to_owned(),
            ),
            (
                ArchiveError::DriveLetterPath { name: name() },
                "runtime archive contains a drive-letter path: top/../evil".to_owned(),
            ),
            (
                ArchiveError::UnsafePath { name: name() },
                "runtime archive contains an unsafe path: top/../evil".to_owned(),
            ),
            (
                ArchiveError::PathNotRelative { path: path() },
                "runtime path must be relative and contain no traversal: /runtimes/demo/tool"
                    .to_owned(),
            ),
            (
                ArchiveError::SymlinkEscapes {
                    name: "lib/a".into(),
                    target: "../../b".into(),
                },
                "runtime archive symbolic link lib/a -> ../../b leads outside the runtime"
                    .to_owned(),
            ),
            (
                ArchiveError::SymlinkLoop { name: "a".into() },
                "runtime archive symbolic link a leads through too many links".to_owned(),
            ),
            (
                ArchiveError::EntryThroughLink { name: "a/b".into() },
                "runtime archive entry a/b would be written through a symbolic link that leaves \
                 the runtime"
                    .to_owned(),
            ),
            (
                ArchiveError::EntryExists { name: "a/b".into() },
                "runtime archive entry a/b would replace a file or link that is already there"
                    .to_owned(),
            ),
            (
                ArchiveError::EntryPathTooLong { name: "a/b".into() },
                "runtime archive entry a/b has a path too long to be checked against symbolic links"
                    .to_owned(),
            ),
            (
                ArchiveError::EntryUnchecked {
                    name: "a/b".into(),
                    at: path(),
                    source: io(),
                },
                "runtime archive entry a/b could not be checked against symbolic links \
                 (/runtimes/demo/tool: denied)"
                    .to_owned(),
            ),
            (
                ArchiveError::TooManyParts,
                "install plan has more archives than an install takes".to_owned(),
            ),
            (
                ArchiveError::PartNotAnArchive,
                "an archive of an install plan must be a ZIP or TAR archive, not a raw executable"
                    .to_owned(),
            ),
            (
                ArchiveError::PartLargerThanStated { bytes: 64 },
                "the archive is larger than the 64 bytes the release states".to_owned(),
            ),
            (
                ArchiveError::Part {
                    number: 2,
                    count: 3,
                    name: "engine.tar.gz".into(),
                    source: Box::new(ArchiveError::NotHttps),
                },
                "archive 2 of 3 (engine.tar.gz): runtime downloads must use HTTPS".to_owned(),
            ),
            (
                ArchiveError::CheckFailed {
                    label: "the engine".into(),
                    source: Box::new(ArchiveError::NotHttps),
                },
                "check \"the engine\" failed: runtime downloads must use HTTPS".to_owned(),
            ),
            (
                ArchiveError::Build(BuildError::OutputMissing { path: path() }),
                "the build did not make /runtimes/demo/tool".to_owned(),
            ),
            (
                ArchiveError::MissingExecutable { path: path() },
                "runtime archive is missing executable /runtimes/demo/tool".to_owned(),
            ),
            (
                ArchiveError::MissingRequiredFile { path: path() },
                "runtime archive is missing required file /runtimes/demo/tool".to_owned(),
            ),
            (
                ArchiveError::Run {
                    program: path(),
                    source: io(),
                },
                "run tool: denied".to_owned(),
            ),
            (
                ArchiveError::ExitedWithStatus {
                    program: path(),
                    status,
                },
                "tool stopped with exit code 3".to_owned(),
            ),
            (
                ArchiveError::DidNotFinish {
                    program: path(),
                    seconds: 20,
                },
                "tool did not finish within 20 seconds".to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn a_failure_the_window_words_carries_a_code_and_no_path() {
        let step = ArchiveError::PythonStep {
            step: PythonStep::Packages,
            fault: InstallFault::DiskFull,
        };
        assert_eq!(step.fault_code(), Some("disk_full"));
        let full = ArchiveError::Io(io::Error::from(io::ErrorKind::StorageFull));
        assert_eq!(full.fault_code(), Some("disk_full"));
        let version = ArchiveError::PythonVersion {
            found: "3.14".into(),
            wanted: "3.10 to 3.13".into(),
        };
        assert_eq!(version.fault_code(), Some("python_unsupported"));
        let tools = ArchiveError::from(BuildError::ToolsMissing {
            missing: vec!["nvcc".into()],
        });
        assert_eq!(tools.fault_code(), Some("build_tools_missing"));
        assert_eq!(ArchiveError::ArchiveTooLarge.fault_code(), None);
        let exited = ArchiveError::ExitedWithStatus {
            program: PathBuf::from("/tmp/staging/job-1/bin/python"),
            status: exit_status(1),
        };
        let words = exited.to_string();
        assert_eq!(words, "python stopped with exit code 1");
        assert!(
            !words.contains("/tmp") && !words.contains("status"),
            "{words}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_only_error_text_is_unchanged() {
        assert_eq!(
            ArchiveError::TarSymlinkOnWindows.to_string(),
            "symbolic links in runtime TAR archives are not supported on Windows"
        );
    }
}
