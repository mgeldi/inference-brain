//! The Windows recipe of Edge0: upstream's own Windows x64 binary release, and the cuBLAS DLLs it
//! leaves to a CUDA Toolkit, beside its engine.
//!
//! Release `v0.3.1` of `Edge0-AI/Edge0` ships `edge0-chat-0.3.1-windows-x64.zip`, built from commit
//! `43ceac675bf94b5a292e56f97a738b0eed15195f`: `edge0-infer.exe` (the launcher and API proxy),
//! `edge0-strata\` with the engine `build\strata.exe` (CUDA 13.1, architectures 7.5, 8.6, 8.9 and
//! 12.0), its launch contract and a bundled Python 3.12 in `.venv\Scripts\`, and the desktop chat
//! app, which is not unpacked. Both programs come from that one commit, so their launch contract
//! (version 5 in this release: version 4 plus the Metal templates of the macOS package and an
//! optional field the CUDA templates do not use) matches. The release README says the engine loads
//! `cublas64_13.dll` from a CUDA Toolkit; the Windows CUDA policy forbids asking for one, so the
//! recipe puts NVIDIA's cuBLAS wheel (13.5, a later release of the same `cublas64_13` line than the
//! 13.1 toolkit the engine was built with) beside `strata.exe`, where Windows finds a DLL first.
//! `edge0-infer` still warns that `CUDA_PATH` holds no cuBLAS and starts the engine anyway, as its
//! documentation states.
//!
//! The release ships no picture reader, and the engine reads a picture only when its launch
//! template names one. A third part puts the CPU reader of Strata 0.1.84 beside the engine
//! (`edge0-strata\build\strata-vision.exe`, [`READER_WINDOWS`]); the launcher writes the template
//! before a start that states images (`launcher::reader_template`). An install made before this
//! part has no reader: a start that states images is refused with the words that name the
//! reinstall, and the model page's switch refuses "on" before it fetches anything.
//!
//! Nothing here is a model or a toolkit. Upstream publishes no Linux binaries: a Linux PC builds
//! both programs from tagged source (`linux_source::edge0`, with the PC's own CUDA 13 toolkit,
//! CMake, Ninja and C++ compiler) and installs the result. [`VERSION`] names the newest Windows archive.

use super::notes::{EDGE0_REQUIREMENT, EDGE0_RUNTIME_ONLY};
use super::windows_optional::{Zip, require_card, total_bytes};
use super::{PcFacts, RecipeError};
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, ProductPlatform, ReleaseFile,
    ValidationCheck,
};
use crate::product::{ComputeCap, DriverVersion};
use std::path::PathBuf;

/// The release the recipe installs, by its tag. The programs of this release still state the one
/// before: `project(edge0 VERSION 0.2.0)` at the tagged commit, so `edge0-infer info` and an adopted
/// checkout of `v0.3.1` read 0.2.0, and the engine inside is edge0-strata 0.1.55 as before.
pub(super) const VERSION: &str = "0.3.1";

const RELEASE: Zip = Zip {
    url: "https://github.com/Edge0-AI/Edge0/releases/download/v0.3.1/edge0-chat-0.3.1-windows-x64.zip",
    sha256: "128cdd9c75e60550ffd1196bef15bf005117d57a65df03e5a434187fead089a8",
    bytes: 276_690_734,
};

/// cuBLAS 13.5 (toolkit 13.5.37), the `cublas64_13.dll` the release's engine (built with 13.1) loads.
const CUBLAS: Zip = Zip {
    url: "https://files.pythonhosted.org/packages/99/73/2c08fc3802d72931af348e8f1cf3a0b013e5dd91a6dcc235af8f52cfcb87/nvidia_cublas-13.5.1.27-py3-none-win_amd64.whl",
    sha256: "234a2e89682080421431d2f2ea422fc2ad7d0b462336ccdfde76c559c906c670",
    bytes: 391_875_500,
};

/// The Windows CPU picture reader, extracted from Strata's RDNA2 archive.
pub(super) const READER_WINDOWS: Zip = Zip {
    url: "https://github.com/Niko1221/Strata/releases/download/v0.2.34/strata-engine-0.1.84-windows-x86_64-hip-rdna2.tar.gz",
    sha256: "bc11fb60bd608b840652493de0d0b51e5bd355a19ec1ceafba6676a04b49f217",
    bytes: 191_979_376,
};

/// The Linux CPU picture reader, extracted from the Qwen engine archive in the stable feed.
pub(super) const READER_LINUX: Zip = Zip {
    url: "https://github.com/Niko1221/Strata/releases/download/v0.2.34/strata-engine-0.1.84-linux-x86_64-hip-rx6000.tar.gz",
    sha256: "ca6ed40419648e4ae9887e1a433b5ab20b75c76a62214fd17cddde537a9ae475",
    bytes: 216_816_170,
};

/// What of the release is unpacked: not its chat app.
const RELEASE_FILES: [&str; 4] = ["edge0-infer.exe", "edge0-strata", "LICENSE", "NOTICE"];
const PROGRAM: &str = "edge0-infer.exe";
const ENGINE_DIR: &str = "edge0-strata/build";
const PYTHON: &str = "edge0-strata/.venv/Scripts/python.exe";

/// The engine's server imports, run with the bundled interpreter: the packages `serve/server.py`
/// needs at start (`edge0-strata/requirements.txt`). The Linux build runs the same line.
pub(super) const SERVER_IMPORTS: &str = "import numpy, jinja2, requests, PIL";

/// The release's compiled architectures, as compute capabilities.
fn built_for(cap: ComputeCap) -> bool {
    matches!((cap.major, cap.minor), (7, 5) | (8, 6) | (8, 9) | (12, 0))
}

/// The install plan of Edge0 on Windows x64.
pub(super) fn windows_plan(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    require_card(facts, "Edge0", EDGE0_REQUIREMENT, |gpu| {
        gpu.compute_cap.is_some_and(built_for)
            && gpu
                .driver_version()
                .is_some_and(|driver| driver >= DriverVersion::new(580, 88))
    })?;
    Ok(plan_of(VERSION, RELEASE.part("", 1, &RELEASE_FILES)))
}

/// The install plan of an Edge0 release the release feed found, with the recipe's own cuBLAS and
/// picture reader. An offer exists only for an engine that is installed on this PC, so the card is
/// not asked about again.
pub(crate) fn release_plan(version: &str, file: &ReleaseFile) -> InstallPlan {
    plan_of(
        version,
        ArchivePart {
            url: format!(
                "https://github.com/Edge0-AI/Edge0/releases/download/{}/{}",
                file.tag, file.name
            ),
            sha256: file.sha256.clone(),
            bytes: file.bytes,
            format: ArchiveFormat::Zip,
            dest: "".into(),
            strip_components: 1,
            include: RELEASE_FILES.map(PathBuf::from).to_vec(),
            exclude: Vec::new(),
        },
    )
}

fn plan_of(version: &str, release: ArchivePart) -> InstallPlan {
    let parts = vec![
        release,
        CUBLAS.part(ENGINE_DIR, 4, &["cublas64_13.dll", "cublasLt64_13.dll"]),
        READER_WINDOWS.tar_gz_part(ENGINE_DIR, 0, &["strata-vision.exe"]),
    ];
    let required = [
        "edge0-strata/build/strata.exe",
        "edge0-strata/build/strata_kq.dll",
        "edge0-strata/build/cublas64_13.dll",
        "edge0-strata/build/cublasLt64_13.dll",
        "edge0-strata/build/strata-vision.exe",
        "edge0-strata/edge0/CONTRACT",
        "edge0-strata/edge0/models/edge0-145b.json",
        "edge0-strata/serve/server.py",
        PYTHON,
    ];
    InstallPlan {
        id: "edge0".into(),
        backend: "edge0".into(),
        label: format!("Edge0 {version} (CUDA 13)"),
        version: version.into(),
        platform: ProductPlatform::Windows,
        architecture: "x86_64".into(),
        known_download_bytes: total_bytes(&parts),
        source: InstallSource::Archives {
            parts,
            executable: PROGRAM.into(),
            required_files: required.into_iter().map(PathBuf::from).collect(),
            checks: vec![
                ValidationCheck {
                    label: "the edge0-strata server packages".into(),
                    program: PYTHON.into(),
                    args: ["-B", "-I", "-c", SERVER_IMPORTS]
                        .map(String::from)
                        .to_vec(),
                },
                ValidationCheck {
                    // `edge0-infer --help` exits 2 (usage); `serve --help` exits 0 (checked on v0.2.0).
                    label: "the edge0-infer serve help".into(),
                    program: PROGRAM.into(),
                    args: vec!["serve".into(), "--help".into()],
                },
            ],
            system_requirements: Vec::new(),
        },
        validation_args: Vec::new(),
        requirements: vec![EDGE0_REQUIREMENT.into(), EDGE0_RUNTIME_ONLY.into()],
        build: None,
        variant: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::recipes::{TestPc, find_on, support_matrix_for};
    use crate::product::types::GpuDevice;

    fn pc_with(name: &str, driver: &str, cap: ComputeCap) -> TestPc {
        let mut pc = TestPc::default();
        pc.hardware.gpu.push(GpuDevice {
            name: name.into(),
            driver: Some(driver.into()),
            compute_cap: Some(cap),
            memory_mib: Some(32_768),
        });
        pc
    }

    #[test]
    fn a_5090_gets_the_release_and_cublas_beside_the_engine() {
        let pc = pc_with("NVIDIA GeForce RTX 5090", "621.14", ComputeCap::new(12, 0));
        let plan = find_on(
            ProductPlatform::Windows,
            "x86_64",
            "edge0",
            None,
            &pc.facts(),
        )
        .unwrap();
        assert_eq!(plan.version, VERSION);
        assert_eq!(plan.backend, "edge0");
        let InstallSource::Archives {
            parts,
            executable,
            required_files,
            checks,
            ..
        } = plan.source
        else {
            panic!("expected an archive plan");
        };
        assert_eq!(executable, PathBuf::from("edge0-infer.exe"));
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1].dest, PathBuf::from("edge0-strata/build"));
        assert_eq!(
            plan.known_download_bytes,
            Some(276_690_734 + 391_875_500 + 191_979_376)
        );
        assert!(
            required_files
                .iter()
                .any(|file| file.ends_with("cublas64_13.dll"))
        );
        assert_eq!(checks.len(), 2);
    }

    #[test]
    fn an_old_driver_or_an_unbuilt_card_is_refused_before_the_download() {
        for pc in [
            pc_with("NVIDIA GeForce RTX 5090", "576.02", ComputeCap::new(12, 0)),
            pc_with("NVIDIA A100", "621.14", ComputeCap::new(8, 0)),
            pc_with("NVIDIA GeForce GTX 1080", "621.14", ComputeCap::new(6, 1)),
        ] {
            assert!(matches!(
                windows_plan(&pc.facts()),
                Err(RecipeError::CudaEngine {
                    backend: "Edge0",
                    ..
                })
            ));
        }
    }

    #[test]
    fn linux_builds_from_source_and_a_system_without_a_recipe_adopts() {
        let row = |platform: &ProductPlatform| {
            support_matrix_for(platform)
                .into_iter()
                .find(|row| row.backend == "edge0")
                .unwrap()
        };
        let pc = pc_with("NVIDIA GeForce RTX 5090", "580.95", ComputeCap::new(12, 0));
        let plan = find_on(ProductPlatform::Linux, "x86_64", "edge0", None, &pc.facts()).unwrap();
        assert_eq!(
            plan.version,
            crate::product::recipes::linux_source::EDGE0_VERSION
        );
        assert!(matches!(plan.source, InstallSource::SourceBuild { .. }));
        for platform in [ProductPlatform::Linux, ProductPlatform::Windows] {
            let row = row(&platform);
            assert!(
                row.install_available && !row.locally_qualified,
                "{platform:?}"
            );
        }
        assert!(!row(&ProductPlatform::Other).install_available);
        let error =
            find_on(ProductPlatform::Other, "x86_64", "edge0", None, &pc.facts()).unwrap_err();
        assert!(matches!(error, RecipeError::NoInstaller { .. }));
    }
}
