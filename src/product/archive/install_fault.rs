//! Why installing a Python engine stopped, as a cause a person can act on.
//!
//! pip and `venv` say why they failed in text for a developer, in the last lines of what they
//! wrote. [`InstallFault::classify`] reads that text once, at the edge, into this enum; everything
//! after it (the error, the job's `error_code`, the window's words in English and German) works
//! from the enum. The matching is on the phrases the tools print, because they print nothing else
//! that states the cause (their exit status is `1` for all of them), and an unrecognised failure is
//! [`InstallFault::Failed`], never a guess.
//!
//! Start at [`InstallFault::classify`]. The order of the checks matters: a dead network makes pip
//! say "No matching distribution found" after its connection errors, so the network is asked first.

/// The cause of a failed step of a Python install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallFault {
    /// The package index has no such version, or none that fits this Python or this system.
    PackageNotFound,
    /// The connection to the package index broke or never came up.
    DownloadInterrupted,
    /// The disk is full.
    DiskFull,
    /// A downloaded file is not the one the lock names.
    ChecksumMismatch,
    /// The install folder may not be written.
    PermissionDenied,
    /// This Python cannot make an environment (no `ensurepip`, no `venv`).
    NoEnvironmentSupport,
    /// The step ran past its deadline and was stopped.
    TimedOut,
    /// The packages installed, but the check that imports the engine failed.
    CheckFailed,
    /// Anything else; the log has the details.
    Failed,
}

/// Phrases that mark a cause, lowercase, searched in the lowercase tail of the log.
const DISK_FULL: &[&str] = &["no space left on device", "errno 28", "disk quota exceeded"];
const CHECKSUM: &[&str] = &["do not match the hashes", "hash mismatch"];
const PERMISSION: &[&str] = &["permission denied", "errno 13"];
const NO_ENVIRONMENT: &[&str] = &[
    "ensurepip is not available",
    "no module named ensurepip",
    "no module named venv",
    "python3-venv",
];
const NETWORK: &[&str] = &[
    "retrying (retry",
    "connection broken",
    "newconnectionerror",
    "connectionerror",
    "read timed out",
    "connect timeout",
    "connection timed out",
    "connection reset",
    "remote end closed",
    "temporary failure in name resolution",
    "name or service not known",
    "network is unreachable",
    "max retries exceeded",
    "incompleteread",
    "protocolerror",
    "ssl:",
];
const NOT_FOUND: &[&str] = &[
    "no matching distribution found",
    "could not find a version that satisfies",
    "http error 404",
    "404 client error",
];

impl InstallFault {
    /// The cause that the end of a tool's output states.
    pub fn classify(output: &str) -> Self {
        let text = output.to_ascii_lowercase();
        let says = |phrases: &[&str]| phrases.iter().any(|phrase| text.contains(phrase));
        if says(DISK_FULL) {
            Self::DiskFull
        } else if says(CHECKSUM) {
            Self::ChecksumMismatch
        } else if says(NO_ENVIRONMENT) {
            Self::NoEnvironmentSupport
        } else if says(PERMISSION) {
            Self::PermissionDenied
        } else if says(NETWORK) {
            Self::DownloadInterrupted
        } else if says(NOT_FOUND) {
            Self::PackageNotFound
        } else {
            Self::Failed
        }
    }

    /// The stable code the job carries as `error_code` and the window words in its own language
    /// (`engines.fault.<code>`).
    pub fn code(self) -> &'static str {
        match self {
            Self::PackageNotFound => "package_not_found",
            Self::DownloadInterrupted => "download_interrupted",
            Self::DiskFull => "disk_full",
            Self::ChecksumMismatch => "checksum_mismatch",
            Self::PermissionDenied => "permission_denied",
            Self::NoEnvironmentSupport => "python_venv_missing",
            Self::TimedOut => "install_timeout",
            Self::CheckFailed => "check_failed",
            Self::Failed => "installer_failed",
        }
    }
}

impl std::fmt::Display for InstallFault {
    /// The cause in plain English, to follow "Installing the packages failed:".
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::PackageNotFound => "this version was not found in the package index",
            Self::DownloadInterrupted => "the download was interrupted",
            Self::DiskFull => "there is not enough disk space",
            Self::ChecksumMismatch => "a downloaded file did not match its checksum, so it was not used",
            Self::PermissionDenied => "Inference Brain may not write to its install folder",
            Self::NoEnvironmentSupport => "this Python cannot make an environment (on Debian and Ubuntu, install the python3-venv package)",
            Self::TimedOut => "it took too long and was stopped",
            Self::CheckFailed => "the engine did not pass its start-up check",
            Self::Failed => "the installer stopped with an error",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What pip and venv print, trimmed to the lines that state the cause. Synthetic: written from
    /// the shape of their messages, not captured from a machine.
    const CASES: &[(&str, InstallFault)] = &[
        (
            "ERROR: Could not find a version that satisfies the requirement freetoken==0.1.3 (from versions: 0.1.1)\nERROR: No matching distribution found for freetoken==0.1.3",
            InstallFault::PackageNotFound,
        ),
        (
            "ERROR: HTTP error 404 while getting https://files.example.org/x.whl",
            InstallFault::PackageNotFound,
        ),
        (
            "WARNING: Retrying (Retry(total=4, connect=None)) after connection broken by 'NewConnectionError(\"Failed to establish a new connection: [Errno -3] Temporary failure in name resolution\")'\nERROR: Could not find a version that satisfies the requirement torch==2.11.0 (from versions: none)\nERROR: No matching distribution found for torch==2.11.0",
            InstallFault::DownloadInterrupted,
        ),
        (
            "pip._vendor.urllib3.exceptions.ReadTimeoutError: HTTPSConnectionPool(host='files.pythonhosted.org', port=443): Read timed out.",
            InstallFault::DownloadInterrupted,
        ),
        (
            "ERROR: Could not install packages due to an OSError: [Errno 28] No space left on device",
            InstallFault::DiskFull,
        ),
        (
            "ERROR: THESE PACKAGES DO NOT MATCH THE HASHES FROM THE REQUIREMENTS FILE. If you have updated the package versions, please update the hashes.",
            InstallFault::ChecksumMismatch,
        ),
        (
            "ERROR: Could not install packages due to an OSError: [Errno 13] Permission denied: '/data/runtimes'",
            InstallFault::PermissionDenied,
        ),
        (
            "The virtual environment was not created successfully because ensurepip is not available. On Debian/Ubuntu systems, you need to install the python3-venv package",
            InstallFault::NoEnvironmentSupport,
        ),
        ("Traceback ... KeyError: 'x'", InstallFault::Failed),
        ("", InstallFault::Failed),
    ];

    #[test]
    fn the_cause_is_read_from_the_end_of_the_tools_output() {
        for (output, fault) in CASES {
            assert_eq!(InstallFault::classify(output), *fault, "{output}");
        }
    }

    #[test]
    fn a_dead_network_wins_over_pips_no_matching_distribution() {
        let output = "WARNING: Retrying (Retry(total=0)) after connection broken\nERROR: No matching distribution found for x==1";
        assert_eq!(
            InstallFault::classify(output),
            InstallFault::DownloadInterrupted
        );
    }

    #[test]
    fn every_fault_has_a_distinct_code_and_plain_words() {
        let all = [
            InstallFault::PackageNotFound,
            InstallFault::DownloadInterrupted,
            InstallFault::DiskFull,
            InstallFault::ChecksumMismatch,
            InstallFault::PermissionDenied,
            InstallFault::NoEnvironmentSupport,
            InstallFault::TimedOut,
            InstallFault::CheckFailed,
            InstallFault::Failed,
        ];
        let mut codes: Vec<&str> = all.iter().map(|fault| fault.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), all.len());
        for fault in all {
            let words = fault.to_string();
            assert!(!words.contains('/') && !words.contains("status"), "{words}");
        }
    }
}
