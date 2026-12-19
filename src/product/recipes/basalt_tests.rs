//! The Basalt recipe's two plans, read as data: the pinned archives with the tree each holds, the
//! Python that runs the server, the CUDA 13 libraries (the PC's own on Linux, app-local DLLs on
//! Windows), the card and driver the release was built for, and the fact that no model and no
//! toolkit is part of the install. Nothing is downloaded and nothing is run.

use super::basalt;
use super::llama_build::TestPc;
use super::notes::{BASELINE_BLACKWELL_ONLY, BASELINE_LINUX, BASELINE_PYTHON, BASELINE_WINDOWS};
use super::{ProductPlatform, RecipeError, find_on};
use crate::product::types::{InstallPlan, InstallSource};
use crate::product::{
    ComputeCap, GpuDevice, HardwareCompatibility, HardwareInventory, ProductError,
};
use std::path::PathBuf;

/// A PC with one card of the architecture the archives are built for and a driver of the R580
/// branch: the RTX 5090 of the brief, which is the machine Basalt's release page describes.
fn blackwell_pc(driver: &str) -> TestPc {
    TestPc {
        hardware: HardwareInventory {
            gpu: vec![GpuDevice {
                name: "NVIDIA GeForce RTX 5090".into(),
                memory_mib: Some(32_768),
                driver: Some(driver.into()),
                compute_cap: Some(ComputeCap::new(12, 0)),
            }],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A PC with an older card: the same maker, another architecture.
fn ampere_pc() -> TestPc {
    TestPc {
        hardware: HardwareInventory {
            gpu: vec![GpuDevice {
                name: "NVIDIA GeForce RTX 3080".into(),
                memory_mib: Some(10_240),
                driver: Some("615.78.08".into()),
                compute_cap: Some(ComputeCap::new(8, 6)),
            }],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn plan(platform: &ProductPlatform, pc: &TestPc) -> Result<InstallPlan, RecipeError> {
    find_on(platform.clone(), "x86_64", "basalt", None, &pc.facts())
}

#[test]
fn windows_reports_the_reason_a_pc_cannot_install_basalt() {
    let mut unknown = blackwell_pc("615.78");
    unknown.hardware.gpu[0].compute_cap = None;
    let mut amd = ampere_pc();
    amd.hardware.gpu[0].name = "AMD Radeon".into();
    amd.hardware.gpu[0].compute_cap = None;
    for (pc, code) in [
        (ampere_pc(), "basalt_gpu_incompatible"),
        (TestPc::default(), "basalt_gpu_unknown"),
        (unknown, "basalt_gpu_unknown"),
        (amd, "basalt_gpu_unknown"),
        (blackwell_pc("[N/A]"), "basalt_gpu_unknown"),
        (blackwell_pc("579.99"), "basalt_driver_old"),
    ] {
        let error = plan(&ProductPlatform::Windows, &pc).unwrap_err();
        assert_eq!(error.fault_code(), Some(code));
    }
}

fn parts(plan: &InstallPlan) -> Vec<&str> {
    match &plan.source {
        InstallSource::Archives { parts, .. } => {
            parts.iter().map(|part| part.url.as_str()).collect()
        }
        other => panic!("Basalt installs parts, not {other:?}"),
    }
}

/// One part of a plan, by the file name its URL ends with.
fn part<'a>(plan: &'a InstallPlan, file: &str) -> &'a crate::product::types::ArchivePart {
    let InstallSource::Archives { parts: held, .. } = &plan.source else {
        panic!("Basalt installs parts")
    };
    held.iter()
        .find(|part| part.url.rsplit('/').next() == Some(file))
        .unwrap_or_else(|| panic!("no part for {file} in {:?}", parts(plan)))
}

fn required(plan: &InstallPlan) -> Vec<String> {
    match &plan.source {
        InstallSource::Archives {
            required_files,
            system_requirements,
            ..
        } => {
            assert!(
                system_requirements.is_empty(),
                "the plan installs what the release holds and asks for no toolkit"
            );
            required_files
                .iter()
                .map(|file| file.to_string_lossy().into_owned())
                .collect()
        }
        other => panic!("Basalt installs parts, not {other:?}"),
    }
}

/// The Linux plan: the pinned release archive with one component stripped at the runtime root, the
/// CUDA 13 runtime libraries, and the interpreter of the install beside `bin/`.
#[test]
fn the_linux_plan_unpacks_the_pinned_release_and_carries_its_own_python() {
    let pc = blackwell_pc("580.95.05");
    let plan = plan(&ProductPlatform::Linux, &pc).expect("Blackwell card");
    assert_eq!(plan.id, "basalt");
    assert_eq!(plan.version, basalt::VERSION);
    assert_eq!(plan.backend, "basalt");
    assert_eq!(plan.architecture, "x86_64");
    let urls = parts(&plan);
    assert_eq!(
        urls[0],
        "https://github.com/jesdga95/basalt/releases/download/v0.10.0/basalt-v0.10.0-linux-x64.tar.gz",
        "the release the brief pins"
    );
    let release = part(&plan, "basalt-v0.10.0-linux-x64.tar.gz");
    assert_eq!(release.bytes, Some(102_612_356));
    assert_eq!(
        release.sha256,
        "9770620da927d1cb6e6d3e0a5235f04f3cd12d49457ae837060ded0833251392"
    );
    assert_eq!(
        urls.len(),
        6,
        "{urls:?}: the release, the two CUDA 13 wheels, the Python, Pillow, then pypdf"
    );
    assert!(
        urls[1].starts_with("https://files.pythonhosted.org/packages/"),
        "the CUDA 13 runtime libraries come from NVIDIA's own packages: {}",
        urls[1]
    );
    assert_eq!(
        urls[3],
        super::strata::linux_python_part("").url,
        "the interpreter comes from the Control archive of the current Strata pin"
    );
    assert_eq!(
        required(&plan),
        [
            "bin/basalt",
            "bin/basalt-vision",
            "pyproject.toml",
            "uv.lock",
            "serve/server.py",
            "tools/model_file.py",
            "python/bin/python3",
            "cuda/libcudart.so.13",
            "cuda/libcublas.so.13",
            "cuda/libcublasLt.so.13",
            "python/lib/python3.12/site-packages/pillow-12.3.0.dist-info/METADATA",
            "python/lib/python3.12/site-packages/pypdf/__init__.py",
            "data/profiles/qwen4exp-40x256.prof",
            "data/profiles/qwen4exp-48x512.prof",
            "data/profiles/hy4flash-42x512.prof",
            "data/profiles/inkling2-24x128.prof",
            "data/profiles/gemma4-30x128.prof",
            "data/profiles/ernie55-43x512.prof",
            "data/profiles/deepseek41-40x384.prof",
            "data/profiles/deepseek41-dspark-3x128.prof",
            "data/profiles/mistral5-72x512.prof",
        ],
        "the tree of the archive, the CUDA 13 libraries of the install, its interpreter and its PDF reader"
    );
    assert_eq!(
        plan.requirements,
        [BASELINE_LINUX.to_owned(), BASELINE_PYTHON.to_owned()],
        "the card and driver floor of the release, and what the install brings"
    );
    assert!(
        plan.known_download_bytes
            .is_some_and(|bytes| bytes > 116_262_205 + 20_000_000),
        "{} bytes",
        plan.known_download_bytes.unwrap_or_default()
    );
}

/// The release archives carry `uv.lock`, which `basalt serve` reads at start; both plans unpack
/// it and require it, so a missing lockfile fails the install instead of the first model switch.
#[test]
fn both_plans_unpack_and_require_the_uv_lock_the_server_reads() {
    for (platform, driver) in [
        (ProductPlatform::Linux, "580.95.05"),
        (ProductPlatform::Windows, "615.78.08"),
    ] {
        let plan = plan(&platform, &blackwell_pc(driver)).expect("Blackwell card");
        let file = if platform == ProductPlatform::Linux {
            "basalt-v0.10.0-linux-x64.tar.gz"
        } else {
            "basalt-v0.10.0-windows-x64.zip"
        };
        let release = part(&plan, file);
        assert!(
            release.include.contains(&PathBuf::from("uv.lock")),
            "{platform:?}: {:?}",
            release.include
        );
        assert!(
            required(&plan).contains(&"uv.lock".to_owned()),
            "{platform:?}: {:?}",
            required(&plan)
        );
    }
}

/// Both plans replace the Control interpreter's Pillow 13.0.0 with the makers' pinned 12.3.0 wheel:
/// the interpreter part leaves the old package out and the wheel supplies the package the server's
/// start check demands.
#[test]
fn both_plans_replace_the_control_pillow_with_the_pinned_wheel() {
    for (platform, driver, site, wheel_file, wheel_include, sha, bytes) in [
        (
            ProductPlatform::Linux,
            "580.95.05",
            "python/lib/python3.12/site-packages",
            "pillow-12.3.0-cp312-cp312-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
            vec!["PIL", "pillow.libs", "pillow-12.3.0.dist-info"],
            "78cb2c6865a35ab8ff8b75fd122f6033b92a62c82801110e48ddd6c936a45d91",
            6_940_830,
        ),
        (
            ProductPlatform::Windows,
            "615.78.08",
            "python/Lib/site-packages",
            "pillow-12.3.0-cp312-cp312-win_amd64.whl",
            vec!["PIL", "pillow-12.3.0.dist-info"],
            "a2b55dd6b2a4c4b7d87ffa56bdb33fdc5fdb9a462173861a7bc097f17d91cb09",
            7_227_137,
        ),
    ] {
        let plan = plan(&platform, &blackwell_pc(driver)).expect("Blackwell card");
        let InstallSource::Archives { parts: held, .. } = &plan.source else {
            panic!("Basalt installs parts");
        };
        let python = held
            .iter()
            .find(|part| part.include.contains(&PathBuf::from("python")))
            .expect("the Control interpreter");
        let excluded = python
            .exclude
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let wanted =
            ["PIL", "pillow.libs", "pillow-13.0.0.dist-info"].map(|name| format!("{site}/{name}"));
        assert_eq!(
            excluded, wanted,
            "{platform:?}: the Control Pillow 13.0.0 is left out"
        );
        let wheel = part(&plan, wheel_file);
        assert_eq!(wheel.dest.to_string_lossy(), site, "{platform:?}");
        assert_eq!(
            wheel.include,
            wheel_include
                .into_iter()
                .map(PathBuf::from)
                .collect::<Vec<_>>(),
            "{platform:?}"
        );
        assert_eq!(
            (wheel.sha256.as_str(), wheel.bytes),
            (sha, Some(bytes)),
            "{platform:?}"
        );
        assert!(
            required(&plan).contains(&format!("{site}/pillow-12.3.0.dist-info/METADATA")),
            "{platform:?}: {:?}",
            required(&plan)
        );
        let InstallSource::Archives { checks, .. } = &plan.source else {
            panic!("Basalt installs parts");
        };
        assert!(
            checks[0]
                .args
                .iter()
                .any(|arg| arg.contains("pillow") && arg.contains("12.3.0")),
            "{platform:?}: {:?}",
            checks[0].args
        );
    }
}

/// What the Linux plan installs of the CUDA 13 runtime `bin/basalt` is linked against: exactly the
/// three libraries the two wheels hold, out of `nvidia/cu13/lib/` in each, into the one `cuda/`
/// folder of the runtime that the launch puts on the loader's path. The plan asked the PC for these
/// libraries before; it brings them now.
#[test]
fn the_linux_plan_installs_only_the_three_cuda_13_libraries_into_one_folder() {
    let pc = blackwell_pc("580.95.05");
    let plan = plan(&ProductPlatform::Linux, &pc).expect("Blackwell card");
    let runtime = part(
        &plan,
        "nvidia_cuda_runtime-13.5.37-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
    );
    let cublas = part(
        &plan,
        "nvidia_cublas-13.5.1.27-py3-none-manylinux_2_27_x86_64.whl",
    );
    assert_eq!(
        (
            runtime.sha256.as_str(),
            runtime.bytes,
            cublas.sha256.as_str(),
            cublas.bytes
        ),
        (
            "df2b79a8852f10d1fef8c848489c49eebb5754051bf870202a862831412b179d",
            Some(2_504_024),
            "db3a1f0c8bc24945a4d195ba199d83f27e650ffdfc0c32e6b8362c314f14d553",
            Some(407_748_877)
        ),
        "the digests and byte sizes of the two wheels"
    );
    let folder = crate::backends::basalt::CUDA_LIBRARIES_FOLDER;
    for wheel in [runtime, cublas] {
        assert_eq!(
            wheel.format,
            crate::product::types::ArchiveFormat::Zip,
            "a wheel is a zip: {}",
            wheel.url
        );
        // Both wheels keep their libraries at `nvidia/cu13/lib/`, three components deep, and both
        // are unpacked into the one folder of the runtime.
        assert_eq!(
            (wheel.dest.as_os_str(), wheel.strip_components),
            (folder.as_ref(), 3),
            "{}",
            wheel.url
        );
    }
    assert_eq!(
        runtime.include,
        [PathBuf::from("libcudart.so.13")],
        "only the runtime library of the runtime wheel, named as it reads after the strip"
    );
    assert_eq!(
        cublas.include,
        [
            PathBuf::from("libcublas.so.13"),
            PathBuf::from("libcublasLt.so.13")
        ],
        "only the two cuBLAS libraries of the cuBLAS wheel"
    );
}

/// Both plans stage `pypdf` — the pin of the makers' `pyproject.toml`, which the server imports
/// lazily to read a PDF — into the `site-packages` folder of the interpreter they unpack themselves.
#[test]
fn both_plans_unpack_pypdf_into_the_site_packages_of_their_python() {
    for (platform, site_packages) in [
        (
            ProductPlatform::Linux,
            "python/lib/python3.12/site-packages",
        ),
        (ProductPlatform::Windows, "python/Lib/site-packages"),
    ] {
        let pc = blackwell_pc(if platform == ProductPlatform::Linux {
            "580.95.05"
        } else {
            "615.78.08"
        });
        let plan = plan(&platform, &pc).expect("Blackwell card");
        let wheel = part(&plan, "pypdf-7.0.1-py3-none-any.whl");
        assert_eq!(
            (
                wheel.sha256.as_str(),
                wheel.bytes,
                wheel.format.clone(),
                wheel.strip_components,
                wheel.dest.as_os_str()
            ),
            (
                "6131b764b046282357037309e7ef2a1b7679d4a5c53eed3db2bfbf7c673ddc2b",
                Some(416_136),
                crate::product::types::ArchiveFormat::Zip,
                0,
                site_packages.as_ref(),
            ),
            "{platform:?}: the pure-Python wheel of the pin, at the root of the interpreter's packages"
        );
        assert_eq!(
            wheel.include,
            [
                PathBuf::from("pypdf"),
                PathBuf::from("pypdf-7.0.1.dist-info")
            ],
            "the package and its own record of the pinned version: {platform:?}"
        );
        assert!(
            required(&plan).contains(&format!("{site_packages}/pypdf/__init__.py")),
            "{platform:?}: {:?}",
            required(&plan)
        );
        let InstallSource::Archives { checks, .. } = &plan.source else {
            panic!("Basalt installs parts")
        };
        let run = checks[0]
            .args
            .iter()
            .map(|arg| arg.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(run.contains("pypdf"), "{platform:?}: {run}");
    }
}

/// The Windows plan: the same tree, and the CUDA 13.5 runtime DLLs unpacked beside the program so
/// the engine finds them without a `PATH`.
#[test]
fn the_windows_plan_carries_the_cuda_runtime_libraries_app_local() {
    let pc = blackwell_pc("615.78.08");
    let plan = plan(&ProductPlatform::Windows, &pc).expect("Blackwell card");
    assert_eq!(
        required(&plan),
        [
            "bin/basalt.exe",
            "bin/basalt-vision.exe",
            "bin/cudart64_13.dll",
            "bin/cublas64_13.dll",
            "bin/cublasLt64_13.dll",
            "pyproject.toml",
            "uv.lock",
            "serve/server.py",
            "tools/model_file.py",
            "python/python.exe",
            "python/Lib/site-packages/pillow-12.3.0.dist-info/METADATA",
            "python/Lib/site-packages/pypdf/__init__.py",
            "data/profiles/qwen4exp-40x256.prof",
            "data/profiles/qwen4exp-48x512.prof",
            "data/profiles/hy4flash-42x512.prof",
            "data/profiles/inkling2-24x128.prof",
            "data/profiles/gemma4-30x128.prof",
            "data/profiles/ernie55-43x512.prof",
            "data/profiles/deepseek41-40x384.prof",
            "data/profiles/deepseek41-dspark-3x128.prof",
            "data/profiles/mistral5-72x512.prof",
        ]
    );
    let InstallSource::Archives { parts, .. } = &plan.source else {
        panic!("Basalt installs parts")
    };
    let release = &parts[0];
    assert_eq!(
        release.url,
        "https://github.com/jesdga95/basalt/releases/download/v0.10.0/basalt-v0.10.0-windows-x64.zip"
    );
    assert_eq!(release.bytes, Some(98_286_673));
    assert_eq!(
        release.sha256,
        "4b73a23ae413702caa71bf60c27fcbc089a5cdb1756b135b4dc9d1ab848a19b6"
    );
    let beside_the_program = parts
        .iter()
        .filter(|part| part.dest == std::path::Path::new("bin"))
        .flat_map(|part| part.include.iter())
        .map(|name| name.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        beside_the_program,
        ["cudart64_13.dll", "cublas64_13.dll", "cublasLt64_13.dll"],
        "the three libraries of the CUDA 13 runtime, at the root of their own archive"
    );
    assert_eq!(
        plan.requirements,
        [BASELINE_WINDOWS.to_owned(), BASELINE_PYTHON.to_owned()]
    );
}

/// The check the install runs proves the Python layer the server imports, on the interpreter the
/// install unpacks; nothing of the engine is started.
#[test]
fn the_check_imports_the_servers_packages_on_the_installed_interpreter() {
    for (platform, python) in [
        (ProductPlatform::Linux, "python/bin/python3"),
        (ProductPlatform::Windows, "python/python.exe"),
    ] {
        let pc = blackwell_pc("580.95.05");
        let said = format!("{platform:?}");
        let plan = plan(&platform, &pc).expect("Blackwell card");
        let InstallSource::Archives { checks, .. } = &plan.source else {
            panic!("Basalt installs parts")
        };
        assert_eq!(checks.len(), 1, "{said}");
        assert_eq!(checks[0].program.to_string_lossy(), python, "{said}");
        let run = checks[0]
            .args
            .iter()
            .map(|arg| arg.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(run.contains("import numpy"), "{run}");
        assert!(
            run.contains("pypdf"),
            "{said}: the server reads a PDF only when its interpreter has pypdf: {run}"
        );
        assert!(!run.contains("basalt"), "{run}");
    }
}

/// A compatible GPU's own driver determines whether it can run the release. The UI receives both
/// figures in the failed plan so it can give the driver update in the person's language.
#[test]
fn a_driver_update_names_the_detected_version_and_the_platform_floor() {
    let pc = blackwell_pc("579.99");
    for (platform, floor) in [
        (ProductPlatform::Linux, "580.95"),
        (ProductPlatform::Windows, "580.0"),
    ] {
        let error = ProductError::Recipe(plan(&platform, &pc).unwrap_err());
        assert_eq!(
            error.job_result(),
            Some(serde_json::json!({
                "error_code": "basalt_driver_old", "found": "579.99", "wanted": floor,
            }))
        );
    }
}

fn hardware_status(pc: &TestPc) -> HardwareCompatibility {
    super::support_for_hardware(&ProductPlatform::Windows, Some(&pc.hardware))
        .iter()
        .find(|row| row.backend == "basalt")
        .unwrap()
        .hardware_compatibility
        .unwrap()
}

#[test]
fn the_engines_screen_and_plan_accept_either_order_of_a_4090_and_a_5090() {
    let mut pc = blackwell_pc("580.0");
    pc.hardware.gpu.push(GpuDevice {
        name: "NVIDIA GeForce RTX 4090".into(),
        memory_mib: Some(24_576),
        driver: Some("580.0".into()),
        compute_cap: Some(ComputeCap::new(8, 9)),
    });
    for _ in 0..2 {
        assert_eq!(hardware_status(&pc), HardwareCompatibility::Compatible);
        assert!(plan(&ProductPlatform::Windows, &pc).is_ok());
        pc.hardware.gpu.reverse();
    }
    pc.hardware.gpu.remove(0);
    assert_eq!(hardware_status(&pc), HardwareCompatibility::IncompatibleGpu);
    assert!(plan(&ProductPlatform::Windows, &pc).is_err());
    pc.hardware.gpu[0].compute_cap = None;
    assert_eq!(hardware_status(&pc), HardwareCompatibility::Unknown);
    pc.hardware.gpu.extend(blackwell_pc("579.99").hardware.gpu);
    assert_eq!(hardware_status(&pc), HardwareCompatibility::Unknown);
    pc.hardware.gpu.remove(0);
    assert_eq!(hardware_status(&pc), HardwareCompatibility::DriverTooOld);
}

/// The support row of the engine says the same thing as the refusal: one card architecture.
#[test]
fn the_support_row_says_what_the_recipe_refuses_on() {
    let row = super::support_matrix_for(&ProductPlatform::Linux)
        .into_iter()
        .find(|row| row.backend == "basalt")
        .expect("a row for basalt");
    assert!(row.install_available, "a pinned release exists");
    assert!(
        row.limitations
            .iter()
            .any(|line| line.as_str() == BASELINE_BLACKWELL_ONLY),
        "{:?}",
        row.limitations
    );
    assert!(
        row.requirements
            .iter()
            .any(|line| line.as_str() == BASELINE_LINUX),
        "{:?}",
        row.requirements
    );
}
