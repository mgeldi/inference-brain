//! The picture reader in the two Edge0 plans: the pinned archive of Strata's release that carries
//! the CPU reader, where each plan unpacks it, where it lands beside the engine, which files the
//! install must find, and what the download adds up to. Synthetic inventories; nothing is
//! fetched. The archive's URL, size and digest were checked against the release (`curl -I`, a
//! download and `sha256sum`) when the pin was written.
use super::llama_build::TestPc;
use super::*;
use crate::product::ComputeCap;
use crate::product::archive::validate_plan;
use crate::product::types::GpuDevice;
use std::path::{Path, PathBuf};

const WINDOWS_ARCHIVE: &str = "strata-engine-0.1.73-windows-x86_64-hip-rdna2.tar.gz";
const WINDOWS_SHA256: &str = "f27a226bae58a19f7f16c8d3309cd56d10b7023860b76476935c519a035f84a9";
const LINUX_ARCHIVE: &str = "strata-engine-0.1.73-linux-x86_64-hip-rx6000.tar.gz";
const LINUX_SHA256: &str = "c1f8a2871c185d1dec88277ce48fff89ec87e4d2e2157b3b2a9acf93a73d679e";

fn rtx_5090(driver: &str) -> TestPc {
    let mut pc = TestPc::default();
    pc.hardware.gpu.push(GpuDevice {
        name: "NVIDIA GeForce RTX 5090".into(),
        driver: Some(driver.into()),
        compute_cap: Some(ComputeCap::new(12, 0)),
        memory_mib: Some(32_768),
    });
    pc
}

fn plan_on(platform: ProductPlatform, driver: &str) -> InstallPlan {
    find_on(platform, "x86_64", "edge0", None, &rtx_5090(driver).facts()).unwrap()
}

fn paths(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn the_windows_plan_unpacks_the_cpu_reader_beside_the_engine() {
    let plan = plan_on(ProductPlatform::Windows, "621.14");
    validate_plan(&plan).unwrap();
    let InstallSource::Archives {
        parts,
        required_files,
        ..
    } = &plan.source
    else {
        panic!("an archive plan");
    };
    let reader = parts.last().unwrap();
    assert_eq!(
        reader.url,
        format!("https://github.com/Niko1221/Strata/releases/download/v0.2.25/{WINDOWS_ARCHIVE}")
    );
    assert_eq!(reader.sha256, WINDOWS_SHA256);
    assert_eq!(reader.bytes, Some(167_481_121));
    assert_eq!(reader.format, ArchiveFormat::TarGz);
    assert_eq!(reader.dest, Path::new("edge0-strata/build"));
    assert_eq!(reader.strip_components, 0);
    assert_eq!(reader.include, [PathBuf::from("strata-vision.exe")]);
    let files = paths(required_files);
    assert!(
        files
            .iter()
            .any(|found| found == "edge0-strata/build/strata-vision.exe"),
        "the reader program is required"
    );
    assert!(
        !files.iter().any(|found| found.ends_with("edge0-120b.json")),
        "a template the launcher tolerates missing does not fail the install"
    );
    let sum: u64 = parts.iter().filter_map(|part| part.bytes).sum();
    assert_eq!(plan.known_download_bytes, Some(sum));
    assert_eq!(sum, 276_690_734 + 391_875_500 + 167_481_121);
}

#[test]
fn the_linux_plan_unpacks_the_reader_and_publishes_it_beside_the_engine() {
    let plan = plan_on(ProductPlatform::Linux, "580.95");
    validate_plan(&plan).unwrap();
    let InstallSource::SourceBuild {
        parts,
        steps,
        outputs,
        required_files,
        ..
    } = &plan.source
    else {
        panic!("a source build");
    };
    let reader = parts.last().unwrap();
    assert_eq!(
        reader.url,
        format!("https://github.com/Niko1221/Strata/releases/download/v0.2.25/{LINUX_ARCHIVE}")
    );
    assert_eq!(reader.sha256, LINUX_SHA256);
    assert_eq!(reader.bytes, Some(191_964_205));
    assert_eq!(reader.format, ArchiveFormat::TarGz);
    assert_eq!(reader.dest, Path::new("strata-reader"));
    assert_eq!(reader.strip_components, 0);
    assert_eq!(reader.include, [PathBuf::from("strata-vision")]);

    let moved = outputs
        .iter()
        .find(|output| output.to == Path::new("edge0-strata/build/strata-vision"))
        .expect("the reader is published beside the engine");
    assert_eq!(moved.from, Path::new("strata-reader/strata-vision"));
    let files = paths(required_files);
    assert!(
        files
            .iter()
            .any(|found| found == "edge0-strata/build/strata-vision"),
        "the reader program is required"
    );
    assert!(
        !files.iter().any(|found| found.ends_with("edge0-120b.json")),
        "a template the launcher tolerates missing does not fail the install"
    );
    assert!(
        steps.iter().all(|step| {
            step.args
                .iter()
                .all(|arg| !arg.contains("strata-vision") && !arg.contains("tools/vision"))
        }),
        "the reader is unpacked, and no step builds it"
    );
    assert_eq!(
        plan.known_download_bytes,
        Some(38_567_152 + 37_513_049 + 96_682_154 + 191_964_205)
    );
}

#[test]
fn both_archives_are_the_release_the_strata_recipe_pins() {
    for (plan, tag, version) in [
        (
            plan_on(ProductPlatform::Windows, "621.14"),
            "v0.2.25",
            strata::WINDOWS_VERSION,
        ),
        (
            plan_on(ProductPlatform::Linux, "580.95"),
            "v0.2.25",
            strata::VERSION,
        ),
    ] {
        let parts = match &plan.source {
            InstallSource::Archives { parts, .. } | InstallSource::SourceBuild { parts, .. } => {
                parts
            }
            other => panic!("not an archive plan: {other:?}"),
        };
        let reader = parts.last().unwrap();
        assert!(
            reader.url.starts_with(&format!(
                "https://github.com/Niko1221/Strata/releases/download/{tag}/"
            )),
            "{}",
            reader.url
        );
        assert!(
            reader.url.contains(&format!("strata-engine-{version}-")),
            "{}",
            reader.url
        );
    }
}
