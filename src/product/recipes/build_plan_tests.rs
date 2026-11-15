//! The plan `find` makes for llama.cpp when the caller names no build: one plan per platform and
//! PC, checked down to the file, its digest and its size, and the words the plan carries about
//! which build it is and why. `find_on` is driven with a named system so that each platform is
//! checked on any host.
use super::llama_build::TestPc;
use super::*;
use crate::backend_kind::GpuVendor;
use crate::product::types::{BuildKind, GpuDevice, HardwareInventory};

const ALL: [GpuVendor; 3] = [GpuVendor::Nvidia, GpuVendor::Amd, GpuVendor::Intel];

fn rtx() -> HardwareInventory {
    HardwareInventory {
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".into(),
            memory_mib: Some(32_607),
            driver: Some("621.14".into()),
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    }
}

fn pc(hardware: HardwareInventory, loader: bool, cuda: &[u32]) -> TestPc {
    TestPc {
        hardware,
        stack: GpuStack {
            vulkan_loader: loader,
            vulkan_drivers: if loader { ALL.to_vec() } else { Vec::new() },
            cuda_runtimes: cuda
                .iter()
                .map(|&major| (major, CudaRuntime::Fits))
                .collect(),
        },
    }
}

/// What a plan says it downloads: the file name, the digest and the size.
fn download(plan: &InstallPlan) -> (String, String, u64) {
    let InstallSource::Archive { url, sha256, .. } = &plan.source else {
        panic!("a llama.cpp plan is a release archive");
    };
    let name = url.rsplit('/').next().unwrap_or_default().to_owned();
    (
        name,
        sha256.clone(),
        plan.known_download_bytes.expect("the size is pinned"),
    )
}

fn plan_on(platform: ProductPlatform, pc: &TestPc) -> InstallPlan {
    find_on(platform, "x86_64", "llama-cpp", None, &pc.facts()).expect("a llama.cpp plan")
}

fn choice(plan: &InstallPlan) -> (BuildKind, BuildWhy) {
    let build = plan.build.expect("a llama.cpp plan says which build it is");
    (build.kind, build.why)
}

#[test]
fn linux_with_an_nvidia_card_and_the_cuda_libraries_installs_the_cuda_build() {
    let plan = plan_on(ProductPlatform::Linux, &pc(rtx(), true, &[13]));
    assert_eq!(
        download(&plan),
        (
            format!("llama-{LLAMA_RELEASE}-bin-ubuntu-cuda-13.5-x64.tar.gz"),
            "9440f417615bed0e191acef03bff0249117d2be74335358265a6d28475a9baf0".to_owned(),
            178_419_847
        )
    );
    assert_eq!(choice(&plan), (BuildKind::Cuda, BuildWhy::NvidiaCuda));
    assert_eq!(plan.label, format!("llama.cpp cuda-13.5 ({LLAMA_RELEASE})"));
    // The build is in the folder of the install, so it sits beside the one that is there.
    assert_eq!(plan.variant.as_deref(), Some("cuda-13.5"));
    assert_eq!(plan.folder(), format!("{LLAMA_RELEASE}-cuda-13.5"));
    assert_eq!(plan.version, LLAMA_RELEASE, "the tested version is the pin");
    assert!(plan.requirements[0].contains("libcudart.so.13"));
}

#[test]
fn linux_with_the_older_cuda_libraries_installs_the_older_cuda_build() {
    let plan = plan_on(ProductPlatform::Linux, &pc(rtx(), true, &[12]));
    assert_eq!(
        download(&plan),
        (
            format!("llama-{LLAMA_RELEASE}-bin-ubuntu-cuda-12.8-x64.tar.gz"),
            "50c937bec5bbd9f74c99138034f7403283ee21f1943f2429d7b1e4c079eafc11".to_owned(),
            199_223_370
        )
    );
    assert_eq!(choice(&plan), (BuildKind::Cuda, BuildWhy::NvidiaCuda));
}

#[test]
fn linux_with_an_nvidia_card_and_no_cuda_libraries_installs_the_vulkan_build() {
    let plan = plan_on(ProductPlatform::Linux, &pc(rtx(), true, &[]));
    assert_eq!(
        download(&plan),
        (
            format!("llama-{LLAMA_RELEASE}-bin-ubuntu-vulkan-x64.tar.gz"),
            "19b60f00395a3f4954e46a5037695bc1d843404fc9d3124f82a612ecd8fbe9f0".to_owned(),
            36_153_377
        )
    );
    assert_eq!(choice(&plan), (BuildKind::Vulkan, BuildWhy::NvidiaNoCuda));
    assert_eq!(plan.folder(), format!("{LLAMA_RELEASE}-vulkan"));
}

#[test]
fn linux_without_a_card_installs_the_cpu_build() {
    let plan = plan_on(
        ProductPlatform::Linux,
        &pc(HardwareInventory::default(), true, &[13]),
    );
    assert_eq!(
        download(&plan),
        (
            format!("llama-{LLAMA_RELEASE}-bin-ubuntu-x64.tar.gz"),
            "0bc1f091e8916102b6d8f2cf944233a620e90a0f856c72d0ce41150c65c2e72e".to_owned(),
            23_311_084
        )
    );
    assert_eq!(choice(&plan), (BuildKind::Cpu, BuildWhy::NoCard));
    // The processor build keeps the folder every install had before builds had folders.
    assert_eq!(plan.folder(), LLAMA_RELEASE);
}

#[test]
fn linux_with_a_card_and_no_vulkan_loader_installs_the_cpu_build_and_says_why() {
    let plan = plan_on(ProductPlatform::Linux, &pc(rtx(), false, &[]));
    assert_eq!(plan.label, format!("llama.cpp cpu ({LLAMA_RELEASE})"));
    assert_eq!(choice(&plan), (BuildKind::Cpu, BuildWhy::NoVulkanLibrary));
}

#[test]
fn windows_with_a_card_installs_the_vulkan_build_and_without_one_the_cpu_build() {
    // A driver of the CUDA 13.4 branch, which `b11960`'s CUDA build took: the 13.5 build needs 620.
    let mut older = rtx();
    older.gpu[0].driver = Some("618.55".into());
    let plan = plan_on(ProductPlatform::Windows, &pc(older, true, &[]));
    assert_eq!(
        download(&plan),
        (
            format!("llama-{LLAMA_RELEASE}-bin-win-vulkan-x64.zip"),
            "e8d18c6e4210cca87e7307c2ea78363ac8d158e4e1397358ec96ab70b53a0d5e".to_owned(),
            38_090_643
        )
    );
    assert_eq!(
        choice(&plan),
        (BuildKind::Vulkan, BuildWhy::NvidiaOldDriver)
    );
    let bare = plan_on(
        ProductPlatform::Windows,
        &pc(HardwareInventory::default(), true, &[]),
    );
    assert_eq!(
        download(&bare).0,
        format!("llama-{LLAMA_RELEASE}-bin-win-cpu-x64.zip")
    );
    assert_eq!(choice(&bare), (BuildKind::Cpu, BuildWhy::NoCard));
}

#[test]
fn windows_cuda_downloads_the_build_and_its_app_local_dlls_without_a_system_toolkit() {
    let plan = plan_on(ProductPlatform::Windows, &pc(rtx(), false, &[]));
    assert_eq!(choice(&plan), (BuildKind::Cuda, BuildWhy::NvidiaCuda));
    assert_eq!(plan.known_download_bytes, Some(605_860_311));
    let InstallSource::Archives {
        parts,
        executable,
        required_files,
        checks,
        ..
    } = plan.source
    else {
        panic!("Windows CUDA needs two archives");
    };
    assert_eq!(parts.len(), 2);
    assert!(
        parts[0]
            .url
            .ends_with("/b12359/llama-b12359-bin-win-cuda-13.5-x64.zip")
    );
    assert!(
        parts[1]
            .url
            .ends_with("/b12359/cudart-llama-bin-win-cuda-13.5-x64.zip")
    );
    assert!(parts.iter().all(|part| part.dest.as_os_str().is_empty()));
    assert_eq!(executable, PathBuf::from("llama-server.exe"));
    assert!(required_files.contains(&PathBuf::from("cudart64_13.dll")));
    assert_eq!(checks[0].args, ["--version"]);
}

#[test]
fn a_named_build_is_installed_as_named_whatever_the_pc_has() {
    let machine = pc(rtx(), true, &[13]);
    let named = |variant: &str| {
        find_on(
            ProductPlatform::Linux,
            "x86_64",
            "llama-cpp",
            Some(variant),
            &machine.facts(),
        )
    };
    // The build that is the choice says why, named or not.
    let cuda = named("cuda-13.5").expect("the CUDA build");
    assert_eq!(choice(&cuda), (BuildKind::Cuda, BuildWhy::NvidiaCuda));
    // The key an install of the former pin carries in its folder asks for the CUDA 13 build of the
    // pin: the update of a `b11960-cuda-13.4` install is the 13.5 file, in a folder of its own.
    let former = named("cuda-13.4").expect("the CUDA 13 build, by its former key");
    assert_eq!(former.variant.as_deref(), Some("cuda-13.5"));
    assert_eq!(former.folder(), format!("{LLAMA_RELEASE}-cuda-13.5"));
    assert_eq!(download(&former).0, download(&cuda).0);
    let cpu = named("cpu").expect("the processor build");
    assert_eq!(
        download(&cpu).0,
        format!("llama-{LLAMA_RELEASE}-bin-ubuntu-x64.tar.gz")
    );
    assert_eq!(choice(&cpu), (BuildKind::Cpu, BuildWhy::Requested));
    let rocm = named("rocm-10.0").expect("the ROCm build, which no choice makes");
    assert_eq!(choice(&rocm), (BuildKind::Rocm, BuildWhy::Requested));
    assert!(rocm.requirements[0].contains("libamdhip64.so.7"));
    assert_eq!(
        named("cuda").unwrap_err().to_string(),
        "unsupported llama.cpp variant `cuda` for Linux"
    );
}

#[test]
fn a_named_build_the_platform_has_no_file_for_is_refused() {
    let machine = pc(rtx(), true, &[13]);
    let error = find_on(
        ProductPlatform::Windows,
        "x86_64",
        "llama-cpp",
        Some("cuda-12.8"),
        &machine.facts(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "unsupported llama.cpp variant `cuda-12.8` for Windows"
    );
}

#[test]
fn only_x86_64_has_recipes() {
    let machine = TestPc::default();
    let error = find_on(
        ProductPlatform::Linux,
        "aarch64",
        "llama-cpp",
        None,
        &machine.facts(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the current install recipes are x86-64 only; found aarch64"
    );
}

#[test]
fn the_plan_goes_over_the_wire_with_the_build_and_comes_back_without_it() {
    let plan = plan_on(ProductPlatform::Linux, &pc(rtx(), true, &[13]));
    let json = serde_json::to_value(&plan).expect("a plan is JSON");
    assert_eq!(
        json["build"],
        serde_json::json!({"kind": "cuda", "why": "nvidia_cuda"})
    );
    // What comes back from the window is the plan to install: the statement about the build is
    // not read, so a word this version has no variant for cannot refuse an install.
    let read: InstallPlan = serde_json::from_value(json).expect("the plan reads back");
    assert_eq!(read.build, None);
    let mut foreign = serde_json::to_value(&read).expect("a plan is JSON");
    foreign["build"] = serde_json::json!({"kind": "unknown", "why": "unknown"});
    let accepted: InstallPlan = serde_json::from_value(foreign).expect("an install still reads");
    assert_eq!(accepted.build, None);
    let text = serde_json::to_string(&accepted).expect("a plan is JSON");
    assert!(!text.contains("build"), "{text}");
}

#[test]
fn the_cuda_floors_of_the_scan_are_the_versions_of_the_release_files() {
    // `CUDA_BUILDS` is what the scan judges a PC's CUDA libraries by; the release files and the plan's
    // sentences name the same versions, and a release that moves one moves them all.
    for (major, minor) in gpu_stack::CUDA_BUILDS {
        let variant = match major {
            12 => Variant::Cuda12,
            13 => Variant::Cuda13,
            other => panic!("a build for CUDA {other} has no variant here"),
        };
        let version = format!("{major}.{minor}");
        assert_eq!(variant.key(), format!("cuda-{version}"));
        let asset = llama_asset(&ProductPlatform::Linux, variant).expect("a Linux CUDA release");
        assert!(
            asset.name.contains(&format!("-cuda-{version}-")),
            "{} is not the CUDA {version} build",
            asset.name
        );
        let need = llama_requirements(&ProductPlatform::Linux, variant);
        assert!(
            need[0].contains(&format!("CUDA {version} runtime libraries or newer")),
            "{need:?}"
        );
    }
}
