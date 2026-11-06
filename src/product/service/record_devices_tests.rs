//! What an install keeps of the device check (`record_devices`): a staged build that lists a card
//! or none leaves its answer in its folder; a plan that names no build, a source that is no
//! archive, a program that fails and a model that serves leave nothing; and the install does not
//! depend on any of it. The programs are fakes: scripts that print what the real one prints.
#![cfg(unix)]

use super::runtime_actions::{DeviceProbe, record_devices};
use crate::backends::builds::{ProbeCtx, SystemProbeHost};
use crate::product::device_check;
use crate::product::{ArchiveFormat, InstallPlan, InstallSource, ProductPlatform};
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::path::{Path, PathBuf};

const LISTING_WITH_CARD: &str =
    "Available devices:\n  CUDA0: NVIDIA GeForce RTX 5090 (32606 MiB, 31834 MiB free)\n";
const LISTING_WITHOUT_CARD: &str = "Available devices:\n  (none)\n";

fn plan(variant: Option<&str>, source: Option<InstallSource>) -> InstallPlan {
    InstallPlan {
        id: "llama-cpp".into(),
        backend: "llama-cpp".into(),
        label: "llama.cpp".into(),
        version: "b11574".into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: source.unwrap_or_else(|| InstallSource::Archive {
            url: "https://downloads.example.invalid/llama.tar.gz".into(),
            sha256: "ab".repeat(32),
            format: ArchiveFormat::TarGz,
            executable: PathBuf::from("llama-server"),
            required_files: Vec::new(),
            strip_components: 1,
        }),
        validation_args: vec!["--version".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: variant.map(str::to_owned),
    }
}

/// A staged folder whose `llama-server` prints `listing` for `--list-devices`.
fn staged(tmp: &TempDir, listing: &str, exit: u8) -> PathBuf {
    let folder = tmp.join("stage");
    write_fake_server(
        &folder.join("llama-server"),
        &format!(
            "#!/bin/sh\necho ran >> '{}'\ncat <<'EOF'\n{listing}EOF\nexit {exit}\n",
            tmp.join("ran").display()
        ),
    );
    folder
}

fn times_run(tmp: &TempDir) -> usize {
    std::fs::read_to_string(tmp.join("ran")).map_or(0, |text| text.lines().count())
}

fn record(plan: &InstallPlan, folder: &Path, serving: bool) {
    let ctx = ProbeCtx::new(move || serving);
    let probe = DeviceProbe {
        host: &SystemProbeHost,
        ctx: &ctx,
    };
    record_devices(plan, folder, &probe);
}

#[test]
fn a_build_that_lists_a_card_leaves_the_check_in_its_folder() {
    let tmp = TempDir::new("record-devices-card");
    let folder = staged(&tmp, LISTING_WITH_CARD, 0);

    record(&plan(Some("cuda-13.4"), None), &folder, false);

    let check = device_check::read(&folder).expect("a check was kept");
    assert!(check.gpu);
    assert_eq!(check.devices, ["CUDA0"]);
    assert_eq!(times_run(&tmp), 1);
}

#[test]
fn a_build_that_lists_none_leaves_a_check_that_says_so() {
    let tmp = TempDir::new("record-devices-none");
    let folder = staged(&tmp, LISTING_WITHOUT_CARD, 0);

    record(&plan(Some("cuda-13.4"), None), &folder, false);

    let check = device_check::read(&folder).expect("a check was kept");
    assert!(!check.gpu);
    assert!(check.devices.is_empty());
}

#[test]
fn a_plan_that_names_no_build_is_not_asked() {
    let tmp = TempDir::new("record-devices-no-build");
    let folder = staged(&tmp, LISTING_WITH_CARD, 0);

    record(&plan(None, None), &folder, false);

    assert_eq!(times_run(&tmp), 0);
    assert_eq!(device_check::read(&folder), None);
}

#[test]
fn a_source_that_is_no_archive_is_not_asked() {
    let tmp = TempDir::new("record-devices-python");
    let folder = staged(&tmp, LISTING_WITH_CARD, 0);
    let python = InstallSource::PythonEnvironment {
        python: PathBuf::from("python3"),
        packages: vec!["demo==1".into()],
        executable: PathBuf::from("llama-server"),
        lock: crate::product::recipes::python_lock::test_reference(),
    };

    record(&plan(Some("vulkan"), Some(python)), &folder, false);

    assert_eq!(times_run(&tmp), 0);
}

#[test]
fn a_model_that_serves_keeps_the_build_unchecked_and_runs_nothing() {
    let tmp = TempDir::new("record-devices-serving");
    let folder = staged(&tmp, LISTING_WITH_CARD, 0);

    record(&plan(Some("cuda-13.4"), None), &folder, true);

    assert_eq!(
        times_run(&tmp),
        0,
        "no CUDA context is made next to a model"
    );
    assert_eq!(device_check::read(&folder), None);
}

#[test]
fn a_program_that_fails_the_listing_leaves_the_build_unchecked() {
    let tmp = TempDir::new("record-devices-fails");
    let folder = staged(&tmp, LISTING_WITH_CARD, 3);

    record(&plan(Some("cuda-13.4"), None), &folder, false);

    assert_eq!(times_run(&tmp), 1);
    assert_eq!(device_check::read(&folder), None);
}

#[test]
fn a_folder_that_cannot_be_written_to_does_not_fail_anything() {
    let tmp = TempDir::new("record-devices-gone");
    let folder = staged(&tmp, LISTING_WITH_CARD, 0);
    // The file the check would replace is a directory: the write fails, and `record` returns.
    std::fs::create_dir(folder.join(device_check::FILE)).unwrap();

    record(&plan(Some("cuda-13.4"), None), &folder, false);

    assert_eq!(device_check::read(&folder), None);
}
