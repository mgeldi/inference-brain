//! `verify_sha256` and `install_downloaded`: what `install` does once the archive is on disk.
//! The order is verify, extract, check the payload, run the validation command, and a checksum
//! that does not match must stop everything before a single byte is extracted.
//!
//! `install` itself only adds the download in front, which is HTTPS-only; these tests start
//! from a file in the stage, as `install` leaves it.

use super::archive_tests::{TarMember, file, gzip, tar_of};
use super::{ArchiveError, InstallPlan, InstallSource, install_downloaded, verify_sha256};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::{ArchiveFormat, JobStage, ProductPlatform};
use crate::testkit::TempDir;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// A stage directory holding `backend.download`, the way `install` leaves it after the download.
struct Downloaded {
    /// Keeps the directory alive.
    _tmp: TempDir,
    stage: PathBuf,
    archive: Vec<u8>,
    store: JobStore,
    job: JobHandle,
}

impl Downloaded {
    fn new(members: Vec<TarMember>) -> Self {
        let tmp = TempDir::new("product-install");
        let stage = tmp.join("stage");
        std::fs::create_dir(&stage).unwrap();
        let archive = gzip(&tar_of(members));
        std::fs::write(stage.join("backend.download"), &archive).unwrap();
        let store = JobStore::default();
        let job = store.create("install", tmp.join("job.log"));
        Self {
            _tmp: tmp,
            stage,
            archive,
            store,
            job,
        }
    }

    fn downloaded(&self) -> PathBuf {
        self.stage.join("backend.download")
    }

    fn plan(&self, sha256: &str, required: &[&str]) -> InstallPlan {
        InstallPlan {
            id: "demo".into(),
            backend: "llama-cpp".into(),
            label: "demo runtime".into(),
            version: "b1".into(),
            platform: ProductPlatform::current(),
            architecture: "x86_64".into(),
            source: InstallSource::Archive {
                url: "https://downloads.example.invalid/demo.tar.gz".into(),
                sha256: sha256.into(),
                format: ArchiveFormat::TarGz,
                executable: PathBuf::from("tool"),
                required_files: required.iter().map(PathBuf::from).collect(),
                strip_components: 0,
            },
            validation_args: vec!["--version".into()],
            known_download_bytes: None,
            requirements: Vec::new(),
            build: None,
            variant: None,
        }
    }

    fn install(&self, plan: &InstallPlan) -> Result<PathBuf, ArchiveError> {
        install_downloaded(plan, &self.downloaded(), &self.stage, &self.job)
    }

    fn stage_of_job(&self) -> JobStage {
        self.store.snapshots().remove(0).stage
    }
}

// ---- the checksum -----------------------------------------------------------------------

#[test]
fn verify_sha256_accepts_the_pinned_digest_in_either_case() {
    let tmp = TempDir::new("product-verify");
    let path = tmp.write("backend.download", b"abc");
    let digest = sha256_hex(b"abc");

    verify_sha256(&path, &digest).unwrap();
    verify_sha256(&path, &digest.to_ascii_uppercase()).unwrap();
}

#[test]
fn a_sha256_mismatch_reports_both_digests_and_leaves_the_file_alone() {
    let tmp = TempDir::new("product-verify-mismatch");
    let path = tmp.write("backend.download", b"abc");
    let expected = "0".repeat(64);

    let error = verify_sha256(&path, &expected).unwrap_err();

    let ArchiveError::ChecksumMismatch {
        expected: want,
        actual,
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(
        (want.as_str(), actual.as_str()),
        (expected.as_str(), sha256_hex(b"abc").as_str())
    );
    assert_eq!(
        error.to_string(),
        format!(
            "SHA-256 mismatch: expected {expected}, received {}",
            sha256_hex(b"abc")
        )
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"abc");
}

#[test]
fn an_unreadable_download_is_reported_not_treated_as_a_mismatch() {
    let tmp = TempDir::new("product-verify-missing");

    let error = verify_sha256(&tmp.join("no-such-file"), &"0".repeat(64)).unwrap_err();

    assert!(matches!(error, ArchiveError::Io(_)), "{error:?}");
}

// ---- verify, then extract, then check ---------------------------------------------------

#[test]
fn a_checksum_mismatch_extracts_nothing() {
    let download = Downloaded::new(vec![file("tool", 0o755, b"#!/bin/sh\nexit 0\n")]);
    let plan = download.plan(&"0".repeat(64), &[]);

    let error = download.install(&plan).unwrap_err().to_string();

    assert!(
        error.starts_with("SHA-256 mismatch: expected 000"),
        "{error}"
    );
    assert!(error.ends_with(&sha256_hex(&download.archive)), "{error}");
    assert!(
        !download.stage.join("payload").exists(),
        "something was extracted"
    );
    assert!(
        download.downloaded().is_file(),
        "the stage cleanup belongs to the caller"
    );
    assert_eq!(
        download.stage_of_job(),
        JobStage::Verifying,
        "it never reached extraction"
    );
}

#[test]
fn a_cancelled_job_stops_after_verification_and_before_extraction() {
    let download = Downloaded::new(vec![file("tool", 0o755, b"#!/bin/sh\nexit 0\n")]);
    let plan = download.plan(&sha256_hex(&download.archive), &[]);
    download.store.cancel(download.job.id()).unwrap();

    let error = download.install(&plan).unwrap_err().to_string();

    assert_eq!(error, "operation cancelled");
    assert!(!download.stage.join("payload").exists());
    assert_eq!(
        download.stage.read_dir().unwrap().count(),
        1,
        "only the download is in the stage"
    );
}

#[test]
fn a_plan_that_is_not_an_archive_is_refused() {
    let download = Downloaded::new(Vec::new());
    let mut plan = download.plan(&"0".repeat(64), &[]);
    plan.source = InstallSource::PythonEnvironment {
        python: PathBuf::from("python3"),
        packages: vec!["demo==1".into()],
        executable: PathBuf::from("bin/python"),
        lock: crate::product::recipes::python_lock::test_reference(),
    };

    assert_eq!(
        download.install(&plan).unwrap_err().to_string(),
        "install plan is not a release archive"
    );
}

#[cfg(unix)]
mod unix_runs {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A validation target that records its arguments next to itself.
    const RECORDING_TOOL: &[u8] = b"#!/bin/sh\necho \"$@\" > \"$(dirname \"$0\")/validated\"\n";

    #[test]
    fn a_verified_archive_is_extracted_checked_and_validated_in_that_order() {
        let download = Downloaded::new(vec![
            file("tool", 0o644, RECORDING_TOOL),
            file("lib/libx.so", 0o644, b"library"),
        ]);
        let plan = download.plan(&sha256_hex(&download.archive), &["lib/libx.so"]);

        let payload = download.install(&plan).unwrap();

        assert_eq!(payload, download.stage.join("payload"));
        let tool = payload.join("tool");
        assert_eq!(
            std::fs::metadata(&tool).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let recorded = std::fs::read_to_string(payload.join("validated")).unwrap();
        assert_eq!(
            recorded, "--version\n",
            "the validation command ran on the staged tool"
        );
        assert!(
            !download.downloaded().exists(),
            "the verified download is removed"
        );
        assert_eq!(download.stage_of_job(), JobStage::Validating);
    }

    #[test]
    fn a_payload_missing_a_required_file_is_never_run() {
        let download = Downloaded::new(vec![file("tool", 0o755, RECORDING_TOOL)]);
        let plan = download.plan(&sha256_hex(&download.archive), &["lib/libx.so"]);

        let error = download.install(&plan).unwrap_err().to_string();

        assert!(error.contains("missing required file"), "{error}");
        assert!(
            !download.stage.join("payload/validated").exists(),
            "the tool ran"
        );
    }

    #[test]
    fn a_failing_validation_command_fails_the_install() {
        let download = Downloaded::new(vec![file("tool", 0o755, b"#!/bin/sh\nexit 4\n")]);
        let plan = download.plan(&sha256_hex(&download.archive), &[]);

        let error = download.install(&plan).unwrap_err().to_string();

        assert_eq!(error, "tool stopped with exit code 4");
    }
}
