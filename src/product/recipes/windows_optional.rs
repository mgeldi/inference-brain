//! Pinned portable CUDA packages for PolyStrata and the RTX 5090 port of NInfer on Windows, and the
//! pinned-download helpers the Edge0 recipe (`edge0`) and the Linux source recipes (`linux_source`)
//! share: a pinned file ([`Zip`]), the card rules and the NVIDIA cards of the inventory.

pub(super) use super::notes::{NINFER_MODEL, NINFER_REQUIREMENT, POLY_REQUIREMENT};
use super::{PcFacts, RecipeError, strata};
use crate::backend_kind::GpuVendor;
use crate::product::engine_recommendation::Machine;
use crate::product::types::{
    ArchiveFormat, ArchivePart, GpuDevice, HardwareInventory, InstallPlan, InstallSource,
    ProductPlatform, ReleaseFile, ValidationCheck,
};
use crate::product::{ComputeCap, DriverVersion};
use std::path::PathBuf;

pub(crate) const POLY_VERSION: &str = "0.2.20-poly.17";
pub(super) const NINFER_VERSION: &str = "0.9.1";

const POLY_ENGINE: Zip = Zip {
    url: "https://github.com/simplexai-labs/PolyStrata/releases/download/v0.2.20-poly.17/strata-poly-windows-x64-09460b8a0ef23008.zip",
    sha256: "0bfa7e600000e4aa6d6827c9978039eb8a03f0746cf618c1350f4d2d9cda562f",
    bytes: 123_346_790,
};
/// The source of the Python server and tools for both platform recipes.
pub(super) const POLY_SOURCE: Zip = Zip {
    url: "https://codeload.github.com/simplexai-labs/PolyStrata/zip/bac6c1c3e26990e20ba6a17304d3ef5e5d4be63e",
    sha256: "49fbfd7ef7412c7cc874484ab5b463f2285f1548657abc810e985df42372ca31",
    bytes: 67_985_976,
};
/// Where the source of a PolyStrata release is served from, by its tag.
pub(crate) fn polystrata_source_url(tag: &str) -> String {
    format!("https://codeload.github.com/simplexai-labs/PolyStrata/zip/refs/tags/{tag}")
}

/// The parts of a PolyStrata build that change with its version.
pub(super) struct PolyBuild {
    pub(super) version: String,
    pub(super) engine: ArchivePart,
    pub(super) server: ArchivePart,
}

/// The install plan of a PolyStrata release the release feed found: its engine and the source of
/// its tag, with the recipe's own Python and cuBLAS. An offer exists only for an engine that is
/// installed on this PC, so the card is not asked about again.
pub(crate) fn polystrata_release_plan(
    platform: &ProductPlatform,
    version: &str,
    engine: &ReleaseFile,
    source: &ReleaseFile,
) -> Option<InstallPlan> {
    let url = format!(
        "https://github.com/simplexai-labs/PolyStrata/releases/download/{}/{}",
        engine.tag, engine.name
    );
    let part = |format, dest: &str, url, file: &ReleaseFile| ArchivePart {
        url,
        sha256: file.sha256.clone(),
        bytes: file.bytes,
        format,
        dest: dest.into(),
        strip_components: 0,
        include: Vec::new(),
        exclude: Vec::new(),
    };
    let build = |format| PolyBuild {
        version: version.into(),
        engine: part(format, "engine-poly", url, engine),
        server: ArchivePart {
            url: polystrata_source_url(&source.tag),
            sha256: source.sha256.clone(),
            bytes: source.bytes,
            ..poly_server_part()
        },
    };
    match platform {
        ProductPlatform::Windows => Some(poly_windows_plan(build(ArchiveFormat::Zip))),
        ProductPlatform::Linux => Some(super::polystrata_linux::plan_of(build(
            ArchiveFormat::TarGz,
        ))),
        ProductPlatform::Other => None,
    }
}

/// The CUDA 13 cuBLAS wheel pinned by this PolyStrata release's terminal/setup.py (CUDA_WHEELS).
const CUBLAS: Zip = Zip {
    url: "https://files.pythonhosted.org/packages/f3/91/bda39230b7a4c102bb724c21b50823efc63544490a885fea0b604911c0ab/nvidia_cublas-13.0.2.14-py3-none-win_amd64.whl",
    sha256: "5f7a90456b1392db60e28719547ba6e00696bfa81304b6887cf287f9edf2c1d7",
    bytes: 401_887_280,
};
/// The repository NInfer publishes its releases in.
const NINFER_REPOSITORY: &str = "natpate/ninfer-windows";

/// The release archive of NInfer: the file of the release, with the digest and the size the
/// release publishes for it.
const NINFER: Release = Release {
    name: "ninfer-windows-0.9.1-win64-cuda131.zip",
    tag: "v0.9.1",
    sha256: "d05f9df73feb43b47de23cb09ee9b9e79b040afb8d73ae30a0f4c93dea379060",
    bytes: 450_215_373,
};

/// One pinned release file: the name it is carried under, the release that carries it, the digest
/// that pins it, and the size the release states. The address the file is served from is not part
/// of it: the recipe that installs the file builds the address from the release and the name.
pub(super) struct Release {
    pub(super) name: &'static str,
    pub(super) tag: &'static str,
    pub(super) sha256: &'static str,
    pub(super) bytes: u64,
}

impl Release {
    /// The file of the release, as the release feed carries it.
    pub(super) fn file(&self) -> ReleaseFile {
        ReleaseFile {
            name: self.name.to_owned(),
            tag: self.tag.to_owned(),
            sha256: self.sha256.to_owned(),
            bytes: Some(self.bytes),
        }
    }
}

/// Where the release archive of a NInfer build is served from: the one home of that address, asked
/// for by the release and the file's name. Nothing builds a NInfer download address any other way,
/// so a plan never points at a host the recipe did not choose.
fn ninfer_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{NINFER_REPOSITORY}/releases/download/{tag}/{name}")
}

/// The release archive of a NInfer build, as a part of the plan.
fn ninfer_part(file: &ReleaseFile) -> ArchivePart {
    ArchivePart {
        url: ninfer_url(&file.tag, &file.name),
        sha256: file.sha256.clone(),
        bytes: file.bytes,
        format: ArchiveFormat::Zip,
        dest: PathBuf::from(""),
        strip_components: 1,
        include: Vec::new(),
        exclude: Vec::new(),
    }
}

const PYTHON: &str = "python/python.exe";
const POLY_HELP: &str = r#"
import subprocess, sys
from pathlib import Path

root = Path(sys.executable).parent.parent
sys.path.insert(0, str(root / 'terminal'))
import serve.server

result = subprocess.run([str(root / 'engine-poly' / 'strata-poly.exe'), '--help'],
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=25,
                        creationflags=subprocess.CREATE_NO_WINDOW)
if result.returncode != 2 or b'usage: strata-poly --model' not in result.stdout:
    sys.exit('PolyStrata help did not run: ' + result.stdout.decode(errors='replace'))
"#;

/// Server and tools from the release's matching source, in the upstream terminal layout.
pub(super) fn poly_server_part() -> ArchivePart {
    POLY_SOURCE.part(
        "",
        1,
        &[
            "LICENSE",
            "terminal/serve",
            "terminal/tools",
            "terminal/data",
            "terminal/strata_control",
            "terminal/strata_cli",
        ],
    )
}

pub(super) fn polystrata(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    require_card(facts, "PolyStrata", POLY_REQUIREMENT, |gpu| {
        gpu.compute_cap.is_some_and(supported_cap)
            && gpu
                .driver_version()
                .is_some_and(|driver| driver >= DriverVersion::new(580, 88))
    })?;
    Ok(poly_windows_plan(PolyBuild {
        version: POLY_VERSION.into(),
        engine: POLY_ENGINE.part("engine-poly", 0, &[]),
        server: poly_server_part(),
    }))
}

fn poly_windows_plan(build: PolyBuild) -> InstallPlan {
    let parts = vec![
        strata::windows_python_part(),
        build.server,
        build.engine,
        CUBLAS.part("engine-poly", 4, &["cublas64_13.dll", "cublasLt64_13.dll"]),
    ];
    let required = [
        "terminal/serve/server.py",
        "LICENSE",
        "engine-poly/strata-poly.exe",
        "engine-poly/strata-vision.exe",
        "engine-poly/BUILD.json",
        "engine-poly/cublas64_13.dll",
        "engine-poly/cublasLt64_13.dll",
    ];
    InstallPlan {
        id: "polystrata".into(),
        backend: "polystrata".into(),
        label: format!("PolyStrata {} (CUDA 13)", build.version),
        version: build.version,
        platform: ProductPlatform::Windows,
        architecture: "x86_64".into(),
        known_download_bytes: total_bytes(&parts),
        source: InstallSource::Archives {
            parts,
            executable: PYTHON.into(),
            required_files: required.into_iter().map(PathBuf::from).collect(),
            checks: vec![ValidationCheck {
                label: "the PolyStrata server import and engine help".into(),
                program: PYTHON.into(),
                args: ["-B", "-I", "-c", POLY_HELP].map(String::from).to_vec(),
            }],
            system_requirements: Vec::new(),
        },
        validation_args: Vec::new(),
        requirements: vec![POLY_REQUIREMENT.into()],
        build: None,
        variant: None,
    }
}

pub(super) fn ninfer(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    require_card(facts, "NInfer", NINFER_REQUIREMENT, |gpu| {
        ninfer_card(&gpu.name)
            && gpu
                .compute_cap
                .is_some_and(|cap| (cap.major, cap.minor) == (12, 0))
            && gpu
                .driver_version()
                .is_some_and(|driver| driver >= DriverVersion::new(591, 44))
    })?;
    Ok(ninfer_plan_of(NINFER_VERSION, &NINFER.file()))
}

/// The install plan of a NInfer release the release feed found: the release archive of that
/// release.
///
/// What the card of the PC must be is not asked here: an offer exists only for an engine that is
/// installed on this PC, and the install it replaces met the rule.
pub(crate) fn ninfer_release_plan(
    version: &str,
    file: &ReleaseFile,
) -> Result<InstallPlan, RecipeError> {
    Ok(ninfer_plan_of(version, file))
}

/// The plan of a NInfer build, with the release archive it installs.
fn ninfer_plan_of(version: &str, file: &ReleaseFile) -> InstallPlan {
    let program = "ninfer-serve.exe";
    InstallPlan {
        id: "ninfer".into(),
        backend: "ninfer".into(),
        label: format!("NInfer {version} (CUDA 13.1)"),
        version: version.into(),
        platform: ProductPlatform::Windows,
        architecture: "x86_64".into(),
        source: InstallSource::Archives {
            parts: vec![ninfer_part(file)],
            executable: program.into(),
            required_files: Vec::new(),
            checks: vec![ValidationCheck {
                label: "the NInfer server help".into(),
                program: program.into(),
                args: vec!["--help".into()],
            }],
            system_requirements: Vec::new(),
        },
        validation_args: Vec::new(),
        known_download_bytes: file.bytes,
        requirements: vec![NINFER_REQUIREMENT.into(), NINFER_MODEL.into()],
        build: None,
        variant: None,
    }
}

/// The one card NInfer is built for, on either system: its source compiles for `sm_120a` only.
pub(crate) fn ninfer_card(name: &str) -> bool {
    name.ends_with("RTX 5090")
}

pub(super) fn supported_cap(cap: ComputeCap) -> bool {
    matches!((cap.major, cap.minor), (7, 5) | (8, 0..=9) | (12, 0))
}

pub(super) fn require_card(
    facts: &PcFacts<'_>,
    backend: &'static str,
    requirement: &'static str,
    supports: impl Fn(&GpuDevice) -> bool,
) -> Result<(), RecipeError> {
    if nvidia_cards(facts.hardware).into_iter().any(supports) {
        Ok(())
    } else {
        Err(RecipeError::CudaEngine {
            backend,
            requirement,
        })
    }
}

/// The NVIDIA cards of the inventory, in its order.
pub(super) fn nvidia_cards(hardware: &HardwareInventory) -> Vec<&GpuDevice> {
    let cards = Machine::of(hardware).cards;
    hardware
        .gpu
        .iter()
        .zip(cards)
        .filter(|(_, card)| card.vendor == GpuVendor::Nvidia)
        .map(|(gpu, _)| gpu)
        .collect()
}

pub(super) fn total_bytes(parts: &[ArchivePart]) -> Option<u64> {
    parts.iter().map(|part| part.bytes).sum()
}

/// One pinned download, a ZIP or wheel (`part`) or a gzip tarball (`tar_gz_part`): where, its digest
/// and its size.
pub(super) struct Zip {
    pub(super) url: &'static str,
    pub(super) sha256: &'static str,
    pub(super) bytes: u64,
}

impl Zip {
    pub(super) fn part(
        &self,
        dest: &str,
        strip_components: usize,
        include: &[&str],
    ) -> ArchivePart {
        self.part_of(ArchiveFormat::Zip, dest, strip_components, include)
    }

    /// The same download when it is a gzip tarball, as GitHub's `codeload` source archives are.
    pub(super) fn tar_gz_part(
        &self,
        dest: &str,
        strip_components: usize,
        include: &[&str],
    ) -> ArchivePart {
        self.part_of(ArchiveFormat::TarGz, dest, strip_components, include)
    }

    fn part_of(
        &self,
        format: ArchiveFormat,
        dest: &str,
        strip_components: usize,
        include: &[&str],
    ) -> ArchivePart {
        ArchivePart {
            url: self.url.into(),
            sha256: self.sha256.into(),
            bytes: Some(self.bytes),
            format,
            dest: dest.into(),
            strip_components,
            include: include.iter().map(PathBuf::from).collect(),
            exclude: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::recipes::{TestPc, find_on, support_matrix_for};

    #[test]
    fn portable_plans_are_offered_for_a_5090_without_a_toolkit() {
        let mut pc = TestPc::default();
        pc.hardware.gpu.push(GpuDevice {
            name: "NVIDIA GeForce RTX 5090".into(),
            driver: Some("621.01".into()),
            compute_cap: Some(ComputeCap::new(12, 0)),
            memory_mib: Some(32_768),
        });
        for (backend, version) in [("polystrata", POLY_VERSION), ("ninfer", NINFER_VERSION)] {
            let platform = ProductPlatform::Windows;
            let row = support_matrix_for(&platform)
                .into_iter()
                .find(|row| row.backend == backend)
                .unwrap();
            assert!(row.native_supported && row.install_available && !row.locally_qualified);
            let plan = find_on(platform, "x86_64", backend, None, &pc.facts()).unwrap();
            assert_eq!(plan.version, version);
            let InstallSource::Archives { parts, checks, .. } = plan.source else {
                panic!("expected a portable archive plan");
            };
            assert_eq!(plan.known_download_bytes, total_bytes(&parts));
            assert!(!checks.is_empty());
        }
        pc.hardware.gpu[0].driver = Some("580.88".into());
        assert!(polystrata(&pc.facts()).is_ok());
        assert!(matches!(
            ninfer(&pc.facts()),
            Err(RecipeError::CudaEngine { .. })
        ));
        pc.hardware.gpu[0].name = "NVIDIA GeForce RTX 5080".into();
        pc.hardware.gpu[0].driver = Some("621.01".into());
        assert!(polystrata(&pc.facts()).is_ok());
        assert!(matches!(
            ninfer(&pc.facts()),
            Err(RecipeError::CudaEngine { .. })
        ));
    }

    #[test]
    fn the_polystrata_pin_is_the_release_its_engine_and_source_name() {
        // The engine ZIP and the source ZIP come from one release: its tag in the one, its commit
        // (the release's target, 0.2.20-poly.17 = bac6c1c) in the other.
        assert!(
            POLY_ENGINE
                .url
                .contains(&format!("/releases/download/v{POLY_VERSION}/"))
        );
        assert!(
            POLY_SOURCE
                .url
                .ends_with("/bac6c1c3e26990e20ba6a17304d3ef5e5d4be63e")
        );
        for zip in [&POLY_ENGINE, &POLY_SOURCE] {
            assert_eq!(zip.sha256.len(), 64, "{}", zip.url);
            assert!(zip.bytes > 0, "{}", zip.url);
        }
    }
}
