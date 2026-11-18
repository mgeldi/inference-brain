//! The CUDA policy of the Windows setup (docs/backend-installers.md, "Windows CUDA policy"): every
//! NVIDIA engine brings its own CUDA libraries, the driver floor of each recipe stays where the
//! policy writes it, and no recipe installs a CUDA toolkit or asks the system for one.
use super::llama_build::TestPc;
use super::*;
use crate::backend_kind::GpuVendor;
use crate::product::ComputeCap;
use crate::product::types::{BuildKind, GpuDevice, HardwareInventory};

fn pc(driver: &str) -> TestPc {
    TestPc {
        hardware: HardwareInventory {
            gpu: vec![GpuDevice {
                name: "NVIDIA GeForce RTX 5090".into(),
                memory_mib: Some(32_607),
                driver: Some(driver.into()),
                compute_cap: Some(ComputeCap::new(12, 0)),
            }],
            ..HardwareInventory::default()
        },
        stack: GpuStack {
            vulkan_loader: true,
            vulkan_drivers: vec![GpuVendor::Nvidia],
            ..GpuStack::default()
        },
    }
}

fn windows(backend: &str, driver: &str) -> Result<InstallPlan, RecipeError> {
    find_on(
        ProductPlatform::Windows,
        "x86_64",
        backend,
        None,
        &pc(driver).facts(),
    )
}

/// Each Windows NVIDIA engine: the lowest driver it accepts, the one just below it, and a library
/// its files must hold (`None` where the recipe names none: NInfer, see the policy section).
const ENGINES: [(&str, &str, &str, Option<&str>); 8] = [
    ("llama-cpp", "620.00", "619.99", Some("cudart64_13.dll")),
    ("polystrata", "580.88", "580.87", Some("cublas64_")),
    ("ninfer", "591.44", "591.43", None),
    ("vllm", "595.58", "595.57", None),
    ("freetoken", "580.88", "580.87", None),
    ("strata", "576.02", "576.01", Some("cublas64_")),
    ("edge0", "580.88", "580.87", Some("cublas64_")),
    // The archives are built with CUDA 13.0.2; NVIDIA publishes no Windows minimum since 13.0, so
    // the plan asks for the R580 branch the release page names and carries the DLLs itself.
    ("basalt", "580.00", "579.99", Some("cudart64_13.dll")),
];

fn parts(source: &InstallSource) -> (Vec<&str>, &[std::path::PathBuf]) {
    match source {
        InstallSource::Archive {
            url,
            required_files,
            ..
        } => (vec![url], required_files),
        InstallSource::Archives {
            parts,
            required_files,
            system_requirements,
            ..
        } => {
            assert!(
                system_requirements.is_empty(),
                "no host toolkit is asked for"
            );
            (
                parts.iter().map(|part| part.url.as_str()).collect(),
                required_files,
            )
        }
        InstallSource::SourceBuild { .. } => panic!("no Windows recipe builds from source"),
        InstallSource::PythonEnvironment { .. } => (Vec::new(), &[]),
    }
}

#[test]
fn each_windows_cuda_engine_keeps_its_driver_floor_and_brings_its_own_libraries() {
    for (backend, floor, below, library) in ENGINES {
        let plan = windows(backend, floor).unwrap_or_else(|error| panic!("{backend}: {error}"));
        let (urls, required) = parts(&plan.source);
        for url in urls {
            assert!(url.starts_with("https://"), "{backend}: {url}");
            assert!(
                !url.contains("developer.download.nvidia.com"),
                "{backend}: {url}"
            );
        }
        if let Some(library) = library {
            let held = required
                .iter()
                .any(|file| file.to_string_lossy().contains(library));
            assert!(held, "{backend} lists no {library}: {required:?}");
        }
        if matches!(plan.source, InstallSource::PythonEnvironment { .. }) {
            assert!(
                plan.requirements
                    .iter()
                    .any(|note| note == notes::WINDOWS_PYTHON_BUNDLED)
            );
        }
        match backend {
            // llama.cpp falls back to Vulkan below its floor; the others refuse before a download.
            "llama-cpp" => {
                let build = windows(backend, below).unwrap().build.unwrap();
                assert_eq!(
                    (build.kind, build.why),
                    (BuildKind::Vulkan, BuildWhy::NvidiaOldDriver)
                );
            }
            _ => assert!(
                windows(backend, below).is_err(),
                "{backend} runs on driver {below}"
            ),
        }
    }
}

#[test]
fn every_windows_engine_that_installs_on_an_nvidia_card_is_in_the_policy_table() {
    for kind in BackendKind::ALL {
        let name = kind.as_str();
        if windows(name, "999.99").is_ok() {
            assert!(
                ENGINES.iter().any(|row| row.0 == name),
                "{name} has no CUDA policy row"
            );
        }
    }
}

#[test]
fn the_python_locks_of_windows_hold_no_cuda_toolkit() {
    for engine in ["freetoken", "vllm"] {
        let path = format!(
            "{}/python-locks/{engine}/windows-x86_64/requirements.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let lock = std::fs::read_to_string(&path).expect("the committed lock");
        for toolkit in ["nvcc", "cuda-toolkit", "cuda-nvcc"] {
            assert!(!lock.contains(toolkit), "{engine} locks {toolkit}");
        }
    }
}
