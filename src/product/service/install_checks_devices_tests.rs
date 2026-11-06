//! `install_runtime` of an archive plan that names a build, end to end but for the download (the
//! download is HTTPS only, so a test puts the archive where it would arrive): the staged
//! `llama-server`, a script, is run with `--version` by the install's own check and then asked
//! `--list-devices`, and the answer is in the folder the install published. Whatever it says, or
//! whether it was asked at all, the install succeeds. A model that serves, a service nobody told how
//! to ask, a plan that names no build and a program that fails the listing leave no check.
#![cfg(unix)]

use super::*;
use crate::product::archive::ArchiveError;
use crate::product::device_check;
use crate::product::{ArchiveFormat, InstallPlan, InstallSource, ProductPaths, ProductPlatform};
use crate::testkit::TempDir;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// What a real `llama-server` prints for `--list-devices` with a card, and with none.
const WITH_CARD: &str =
    "Available devices:\n  CUDA0: NVIDIA GeForce RTX 5090 (32606 MiB, 31834 MiB free)\n";
const WITHOUT_CARD: &str = "Available devices:\n  (none)\n";

/// A `llama-server` that passes `--version`, answers `--list-devices` with `listing` and `exit`.
fn llama_server(listing: &str, exit: u8) -> String {
    format!(
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'version: 11574 (abc1234)'; exit 0;;\n  --list-devices) cat <<'EOF'\n{listing}EOF\n  exit {exit};;\nesac\nexit 2\n"
    )
}

/// The archive that holds that one program, gzipped, as the download of a release would.
fn archive_of(script: &str) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_path("llama-server").unwrap();
    header.set_size(script.len() as u64);
    header.set_mode(0o755);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_cksum();
    builder.append(&header, script.as_bytes()).unwrap();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut encoder, &builder.into_inner().unwrap()).unwrap();
    encoder.finish().unwrap()
}

struct Fixture {
    _tmp: TempDir,
    paths: ProductPaths,
    service: ProductService,
    plan: InstallPlan,
}

impl Fixture {
    /// A service whose download is `script` in an archive, and a plan of the build `variant`.
    fn new(script: &str, variant: Option<&str>) -> Self {
        let tmp = TempDir::new("product-install-devices");
        let paths = ProductPaths::from_root(tmp.join("app"));
        let bytes = archive_of(script);
        let sha256 = format!("{:x}", Sha256::digest(&bytes));
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .unwrap()
        .with_archive_fetch(Arc::new(move |_url, destination, _job| {
            std::fs::write(destination, &bytes).map_err(ArchiveError::from)
        }));
        let plan = InstallPlan {
            id: "llama-cpp".into(),
            backend: "llama-cpp".into(),
            label: "llama.cpp".into(),
            version: "b11574".into(),
            platform: ProductPlatform::current(),
            architecture: std::env::consts::ARCH.into(),
            source: InstallSource::Archive {
                url: "https://downloads.example.invalid/llama.tar.gz".into(),
                sha256,
                format: ArchiveFormat::TarGz,
                executable: PathBuf::from("llama-server"),
                required_files: Vec::new(),
                strip_components: 0,
            },
            validation_args: vec!["--version".into()],
            known_download_bytes: None,
            requirements: Vec::new(),
            build: None,
            variant: variant.map(str::to_owned),
        };
        Self {
            _tmp: tmp,
            paths,
            service,
            plan,
        }
    }

    /// Installs the plan; the install is expected to succeed.
    fn install(&self) -> PathBuf {
        let job = self
            .service
            .inner
            .jobs
            .create("install", self.paths.root.join("job.log"));
        self.service
            .install_runtime(&self.service.binding(), &self.plan, &job)
            .expect("the install succeeds whatever the check found");
        self.paths
            .runtimes
            .join("llama-cpp")
            .join(self.plan.folder())
    }
}

#[test]
fn an_install_asks_the_build_what_it_can_drive_and_keeps_the_answer_in_its_folder() {
    let fixture = Fixture::new(&llama_server(WITH_CARD, 0), Some("cuda-13.4"));
    fixture.service.set_model_serving(|| false);

    let folder = fixture.install();

    assert!(folder.ends_with("llama-cpp/b11574-cuda-13.4"), "{folder:?}");
    let check = device_check::read(&folder).expect("the published folder holds the check");
    assert!(check.gpu);
    assert_eq!(check.devices, ["CUDA0"]);
}

#[test]
fn a_build_that_lists_no_device_is_installed_all_the_same_and_the_check_says_so() {
    let fixture = Fixture::new(&llama_server(WITHOUT_CARD, 0), Some("cuda-13.4"));
    fixture.service.set_model_serving(|| false);

    let folder = fixture.install();

    let check = device_check::read(&folder).expect("the check is kept");
    assert!(!check.gpu, "{check:?}");
    assert!(
        folder.join("llama-server").is_file(),
        "the build is there, and registered"
    );
}

#[test]
fn a_service_nobody_told_how_to_ask_runs_no_check() {
    let fixture = Fixture::new(&llama_server(WITH_CARD, 0), Some("cuda-13.4"));

    let folder = fixture.install();

    assert_eq!(device_check::read(&folder), None);
}

#[test]
fn a_model_that_serves_keeps_the_install_from_asking() {
    let fixture = Fixture::new(&llama_server(WITH_CARD, 0), Some("cuda-13.4"));
    fixture.service.set_model_serving(|| true);

    let folder = fixture.install();

    assert_eq!(device_check::read(&folder), None);
}

#[test]
fn a_plan_that_names_no_build_is_not_asked() {
    let fixture = Fixture::new(&llama_server(WITH_CARD, 0), None);
    fixture.service.set_model_serving(|| false);

    let folder = fixture.install();

    assert!(folder.ends_with("llama-cpp/b11574"), "{folder:?}");
    assert_eq!(device_check::read(&folder), None);
}

#[test]
fn a_build_that_fails_the_listing_is_installed_unchecked() {
    let fixture = Fixture::new(&llama_server(WITH_CARD, 3), Some("vulkan"));
    fixture.service.set_model_serving(|| false);

    let folder = fixture.install();

    assert_eq!(device_check::read(&folder), None);
}
