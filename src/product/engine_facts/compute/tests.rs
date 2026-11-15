//! Where a build runs, as a table: what the folder holds, what the install found and what the PC
//! offers now, and the reading that comes of them; then the reading of real folders.
use super::*;
use crate::product::gpu_facts::ComputeCap;
use crate::product::recipes::TestPc;
use crate::product::types::GpuDevice;
use crate::testkit::TempDir;

fn rtx() -> HardwareInventory {
    HardwareInventory {
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".into(),
            memory_mib: Some(32_607),
            driver: Some("621.14".into()),
            compute_cap: Some(ComputeCap::new(12, 0)),
        }],
        ..HardwareInventory::default()
    }
}

fn stack(loader: bool, drivers: &[GpuVendor], cuda: &[u32]) -> GpuStack {
    GpuStack {
        vulkan_loader: loader,
        vulkan_drivers: drivers.to_vec(),
        cuda_runtimes: cuda
            .iter()
            .map(|&major| (major, CudaRuntime::Fits))
            .collect(),
    }
}

/// A stack whose CUDA runtimes are named with the state their files state.
fn stack_of(loader: bool, drivers: &[GpuVendor], cuda: &[(u32, CudaRuntime)]) -> GpuStack {
    GpuStack {
        vulkan_loader: loader,
        vulkan_drivers: drivers.to_vec(),
        cuda_runtimes: cuda.to_vec(),
    }
}

const NVIDIA: [GpuVendor; 1] = [GpuVendor::Nvidia];

fn build(kind: BuildKind, variant: Option<Variant>) -> Installed {
    Installed { kind, variant }
}

fn check(gpu: bool) -> DeviceCheck {
    DeviceCheck {
        gpu,
        devices: if gpu {
            vec!["CUDA0".into()]
        } else {
            Vec::new()
        },
    }
}

fn switch(kind: BuildKind, variant: &str) -> Option<BuildSwitch> {
    Some(BuildSwitch {
        kind,
        variant: variant.into(),
        kept: false,
    })
}

/// The offer to go back to a build the registration kept.
fn go_back_to(kind: BuildKind, variant: &str) -> Option<BuildSwitch> {
    Some(BuildSwitch {
        kept: true,
        ..switch(kind, variant)?
    })
}

fn processor(why: Option<ProcessorWhy>, switch: Option<BuildSwitch>) -> Option<BuildCompute> {
    Some(BuildCompute {
        on: ComputeOn::Processor,
        why,
        switch,
        optional: None,
    })
}

#[test]
fn a_working_windows_vulkan_build_offers_the_compatible_cuda_build() {
    let pc = TestPc {
        hardware: rtx(),
        stack: stack(true, &NVIDIA, &[]),
    };
    let found = decide(
        build(BuildKind::Vulkan, Some(Variant::Vulkan)),
        Some(&check(true)),
        &ProductPlatform::Windows,
        &pc.facts(),
        &[],
    );
    assert_eq!(
        found,
        Some(BuildCompute {
            on: ComputeOn::Gpu,
            why: None,
            switch: switch(BuildKind::Cuda, "cuda-13.5"),
            optional: None,
        })
    );
    let unchecked = decide(
        build(BuildKind::Vulkan, Some(Variant::Vulkan)),
        None,
        &ProductPlatform::Windows,
        &pc.facts(),
        &[],
    );
    assert_eq!(
        unchecked,
        Some(BuildCompute {
            on: ComputeOn::Unknown,
            why: None,
            switch: switch(BuildKind::Cuda, "cuda-13.5"),
            optional: None,
        })
    );
}

/// One row: the installed build, what the install found, the PC, and the reading.
struct Row {
    what: &'static str,
    platform: ProductPlatform,
    installed: Installed,
    check: Option<DeviceCheck>,
    hardware: HardwareInventory,
    stack: GpuStack,
    /// The builds of the revisions the registration kept, oldest first.
    kept: Vec<Option<Variant>>,
    expected: Option<BuildCompute>,
}

impl Row {
    fn after_a_roll_back_from(mut self, kept: Vec<Option<Variant>>) -> Self {
        self.kept = kept;
        self
    }
}

fn linux(
    what: &'static str,
    installed: Installed,
    check: Option<DeviceCheck>,
    stack: GpuStack,
    expected: Option<BuildCompute>,
) -> Row {
    Row {
        what,
        platform: ProductPlatform::Linux,
        installed,
        check,
        hardware: rtx(),
        stack,
        kept: Vec::new(),
        expected,
    }
}

fn rows() -> Vec<Row> {
    use BuildKind::{Cpu, Cuda, Vulkan};
    use ProcessorWhy::*;
    let cpu = build(Cpu, None);
    let cuda_13 = build(Cuda, Some(Variant::Cuda13));
    let all = [GpuVendor::Nvidia, GpuVendor::Amd, GpuVendor::Intel];
    vec![
        linux(
            "the processor build on a PC that can run CUDA now: the switch is the CUDA build",
            cpu,
            None,
            stack(true, &NVIDIA, &[13]),
            processor(Some(CpuBuild), switch(Cuda, "cuda-13.5")),
        ),
        linux(
            "the processor build where only Vulkan works: the switch is Vulkan",
            cpu,
            Some(check(false)),
            stack(true, &NVIDIA, &[]),
            processor(Some(CpuBuild), switch(Vulkan, "vulkan")),
        ),
        linux(
            "the processor build and no Vulkan library: the reason is the library, there is no switch",
            cpu,
            None,
            stack(false, &[], &[]),
            processor(Some(MissingVulkanLoader), None),
        ),
        linux(
            "the processor build and Vulkan without a driver for the card",
            cpu,
            None,
            stack(true, &[GpuVendor::Amd], &[]),
            processor(Some(MissingVulkanDriver), None),
        ),
        linux(
            "the CUDA build that found no device and no CUDA libraries: Vulkan is the way",
            cuda_13,
            Some(check(false)),
            stack(true, &NVIDIA, &[]),
            processor(Some(MissingCudaLibraries), switch(Vulkan, "vulkan")),
        ),
        linux(
            "the CUDA build that found no device where the CUDA libraries are older than the build: the libraries are there, so not \"missing\", and Vulkan is the way",
            cuda_13,
            Some(check(false)),
            stack_of(true, &NVIDIA, &[(12, CudaRuntime::Old)]),
            processor(Some(OldCudaLibraries), switch(Vulkan, "vulkan")),
        ),
        linux(
            "the CUDA build whose own runtime is old and the other major's fits: its own libraries are the old ones, and the switch is the other build",
            build(Cuda, Some(Variant::Cuda13)),
            Some(check(false)),
            stack_of(true, &NVIDIA, &[(13, CudaRuntime::Old), (12, CudaRuntime::Fits)]),
            processor(Some(OldCudaLibrariesOtherMajorFits), switch(Cuda, "cuda-12.8")),
        ),
        linux(
            "the same reading with the majors the other way round: the CUDA 12 build's own runtime is old, the CUDA 13 one fits",
            build(Cuda, Some(Variant::Cuda12)),
            Some(check(false)),
            stack_of(true, &NVIDIA, &[(12, CudaRuntime::Old), (13, CudaRuntime::Fits)]),
            processor(Some(OldCudaLibrariesOtherMajorFits), switch(Cuda, "cuda-13.5")),
        ),
        linux(
            "a CUDA 13 build where only the CUDA 12 libraries fit: the libraries are there, so not missing, and the switch is the other build",
            build(Cuda, Some(Variant::Cuda13)),
            Some(check(false)),
            stack_of(true, &NVIDIA, &[(12, CudaRuntime::Fits)]),
            processor(Some(OldCudaLibraries), switch(Cuda, "cuda-12.8")),
        ),
        linux(
            "the CUDA build that found no device though the libraries look fine: nothing else to offer",
            cuda_13,
            Some(check(false)),
            stack(true, &NVIDIA, &[13]),
            processor(Some(BackendNotLoaded), None),
        ),
        linux(
            "the CUDA 12 build that found no device where CUDA 13 would load: the newer build",
            build(Cuda, Some(Variant::Cuda12)),
            Some(check(false)),
            stack(true, &NVIDIA, &[12, 13]),
            processor(Some(BackendNotLoaded), switch(Cuda, "cuda-13.5")),
        ),
        linux(
            "a CUDA build whose exact build the folder does not say is judged by its kind",
            build(Cuda, None),
            Some(check(false)),
            stack(true, &NVIDIA, &[13]),
            processor(Some(BackendNotLoaded), None),
        ),
        linux(
            "the Vulkan build without the loader, where CUDA works: the CUDA build",
            build(Vulkan, Some(Variant::Vulkan)),
            Some(check(false)),
            stack(false, &[], &[13]),
            processor(Some(MissingVulkanLoader), switch(Cuda, "cuda-13.5")),
        ),
        linux(
            "the Vulkan build with the loader and no driver for the card",
            build(Vulkan, Some(Variant::Vulkan)),
            Some(check(false)),
            stack(true, &[GpuVendor::Amd], &[]),
            processor(Some(MissingVulkanDriver), None),
        ),
        linux(
            "the Vulkan build that found no device with everything in place",
            build(Vulkan, Some(Variant::Vulkan)),
            Some(check(false)),
            stack(true, &NVIDIA, &[]),
            processor(Some(BackendNotLoaded), None),
        ),
        linux(
            "after a roll back the CUDA build is the kept revision: the offer is to go back to it",
            cpu,
            None,
            stack(true, &NVIDIA, &[13]),
            processor(Some(CpuBuild), go_back_to(Cuda, "cuda-13.5")),
        )
        .after_a_roll_back_from(vec![Some(Variant::Cuda13)]),
        linux(
            "the kept revision a roll back reaches is the newest one, whatever is older",
            cpu,
            None,
            stack(true, &NVIDIA, &[13]),
            processor(Some(CpuBuild), go_back_to(Cuda, "cuda-13.5")),
        )
        .after_a_roll_back_from(vec![Some(Variant::Vulkan), Some(Variant::Cuda13)]),
        linux(
            "an older kept revision is out of a roll back's reach and an install of it is refused: no offer",
            cpu,
            None,
            stack(true, &NVIDIA, &[13]),
            processor(Some(CpuBuild), None),
        )
        .after_a_roll_back_from(vec![Some(Variant::Cuda13), Some(Variant::Vulkan)]),
        linux(
            "a kept revision of another build does not stand in the way of an install",
            cpu,
            None,
            stack(true, &NVIDIA, &[13]),
            processor(Some(CpuBuild), switch(Cuda, "cuda-13.5")),
        )
        .after_a_roll_back_from(vec![Some(Variant::Vulkan)]),
        linux(
            "a kept revision that is no known build, or whose program is gone, is no stand either",
            cpu,
            None,
            stack(true, &NVIDIA, &[13]),
            processor(Some(CpuBuild), switch(Cuda, "cuda-13.5")),
        )
        .after_a_roll_back_from(vec![None, None]),
        linux(
            "a build on the card has nothing to explain",
            cuda_13,
            Some(check(true)),
            stack(true, &NVIDIA, &[13]),
            Some(BuildCompute {
                on: ComputeOn::Gpu,
                why: None,
                switch: None,
                optional: None,
            }),
        ),
        linux(
            "a GPU build nobody asked says nothing",
            cuda_13,
            None,
            stack(true, &NVIDIA, &[13]),
            None,
        ),
        Row {
            what: "a PC with no card: the processor build is the one it needs",
            platform: ProductPlatform::Linux,
            installed: cpu,
            check: None,
            hardware: HardwareInventory::default(),
            stack: stack(true, &all, &[13]),
            kept: Vec::new(),
            expected: processor(None, None),
        },
        Row {
            what: "Windows: the processor build and a compatible NVIDIA card: the switch is CUDA",
            platform: ProductPlatform::Windows,
            installed: cpu,
            check: None,
            hardware: rtx(),
            stack: stack(true, &all, &[]),
            kept: Vec::new(),
            expected: processor(Some(CpuBuild), switch(Cuda, "cuda-13.5")),
        },
    ]
}

#[test]
fn where_a_build_runs_follows_what_it_is_what_the_install_found_and_what_the_pc_offers() {
    for row in rows() {
        let pc = TestPc {
            hardware: row.hardware,
            stack: row.stack,
        };
        let found = decide(
            row.installed,
            row.check.as_ref(),
            &row.platform,
            &pc.facts(),
            &row.kept,
        );
        assert_eq!(found, row.expected, "{}", row.what);
    }
}

#[test]
fn a_reading_goes_over_the_wire_in_words_the_window_has() {
    let reading = processor(
        Some(ProcessorWhy::MissingCudaLibraries),
        switch(BuildKind::Vulkan, "vulkan"),
    )
    .expect("a reading");
    assert_eq!(
        serde_json::to_value(&reading).unwrap(),
        serde_json::json!({
            "on": "processor",
            "why": "missing_cuda_libraries",
            "switch": {"kind": "vulkan", "variant": "vulkan"},
        })
    );
    // The word of the build whose CUDA libraries are older than it needs is its own, with its own
    // sentence in the window (`engines.compute.why.old_cuda_libraries`).
    assert_eq!(
        serde_json::to_value(ProcessorWhy::OldCudaLibraries).unwrap(),
        serde_json::json!("old_cuda_libraries")
    );
    // So is the word of the build whose own major's libraries are old and the other major's fit
    // (`engines.compute.why.old_cuda_libraries_other_major_fits`).
    assert_eq!(
        serde_json::to_value(ProcessorWhy::OldCudaLibrariesOtherMajorFits).unwrap(),
        serde_json::json!("old_cuda_libraries_other_major_fits")
    );
    let on_the_card = BuildCompute {
        on: ComputeOn::Gpu,
        why: None,
        switch: None,
        optional: None,
    };
    assert_eq!(
        serde_json::to_value(on_the_card).unwrap(),
        serde_json::json!({"on": "gpu"})
    );
}

#[test]
fn the_kind_of_a_build_is_the_backend_library_in_its_folder_and_the_build_the_folders_name() {
    let tmp = TempDir::new("compute-installed");
    let cases = [
        ("b11574", None, BuildKind::Cpu, None),
        (
            "b11574-cuda-13.4",
            Some("libggml-cuda.so"),
            BuildKind::Cuda,
            Some(Variant::Cuda13),
        ),
        // The key the pin gives the CUDA 13 build now, and above the one it had up to `b11960`.
        (
            "b12359-cuda-13.5",
            Some("libggml-cuda.so"),
            BuildKind::Cuda,
            Some(Variant::Cuda13),
        ),
        (
            "b11574-cuda-12.8",
            Some("libggml-cuda.so"),
            BuildKind::Cuda,
            Some(Variant::Cuda12),
        ),
        (
            "b11574-vulkan",
            Some("libggml-vulkan.so"),
            BuildKind::Vulkan,
            Some(Variant::Vulkan),
        ),
        ("b11574", Some("libggml-vulkan.so"), BuildKind::Vulkan, None),
        (
            "b11574-rocm-10.0",
            Some("libggml-hip.so"),
            BuildKind::Rocm,
            Some(Variant::Rocm),
        ),
        ("b11574", Some("ggml-cuda.dll"), BuildKind::Cuda, None),
        // A folder that says one build and holds another is the files' word.
        ("b11574-cuda-13.4", None, BuildKind::Cpu, None),
    ];
    for (number, (folder, library, kind, variant)) in cases.into_iter().enumerate() {
        let own = tmp.join(format!("{number}/{folder}"));
        std::fs::create_dir_all(&own).unwrap();
        if let Some(library) = library {
            std::fs::write(own.join(library), b"x").unwrap();
        }
        assert_eq!(
            installed(&own),
            Installed { kind, variant },
            "{folder} {library:?}"
        );
    }
}

#[test]
fn a_folder_is_read_with_its_check_and_the_pc() {
    let tmp = TempDir::new("compute-of");
    let folder = tmp.join("b11574");
    std::fs::create_dir_all(&folder).unwrap();
    let pc = TestPc {
        hardware: rtx(),
        stack: stack(true, &NVIDIA, &[13]),
    };
    let read = |folder: &std::path::Path| {
        of(
            folder,
            &ProductPlatform::Linux,
            &pc.hardware,
            &pc.stack,
            &[],
        )
    };

    // No GPU library in it: the processor build, and the PC could do better.
    assert_eq!(
        read(&folder),
        processor(
            Some(ProcessorWhy::CpuBuild),
            switch(BuildKind::Cuda, "cuda-13.5")
        )
    );

    // A CUDA build that was checked and listed a card.
    let cuda = tmp.join("b11574-cuda-13.4");
    tmp.write("b11574-cuda-13.4/libggml-cuda.so", b"x");
    assert_eq!(read(&cuda), None, "a GPU build nobody asked says nothing");
    device_check::write(&cuda, &check(true)).unwrap();
    assert_eq!(read(&cuda).map(|reading| reading.on), Some(ComputeOn::Gpu));
    device_check::write(&cuda, &check(false)).unwrap();
    assert_eq!(
        read(&cuda),
        processor(Some(ProcessorWhy::BackendNotLoaded), None)
    );
}

fn radeons(count: usize) -> HardwareInventory {
    HardwareInventory {
        gpu: vec![
            GpuDevice {
                name: "AMD Radeon RX 7900 XTX".into(),
                memory_mib: Some(24_576),
                driver: None,
                compute_cap: None,
            };
            count
        ],
        ..HardwareInventory::default()
    }
}

/// The reading of `installed` on a PC with `hardware`, its device check saying the card is used.
fn reading(
    platform: &ProductPlatform,
    installed: Installed,
    hardware: HardwareInventory,
) -> Option<BuildCompute> {
    let pc = TestPc {
        hardware,
        stack: stack(true, &[GpuVendor::Amd, GpuVendor::Nvidia], &[]),
    };
    decide(installed, Some(&check(true)), platform, &pc.facts(), &[])
}

#[test]
fn an_amd_card_on_windows_is_offered_rocm_once_beside_vulkan() {
    let vulkan = build(BuildKind::Vulkan, Some(Variant::Vulkan));
    for cards in [1, 2] {
        let found = reading(&ProductPlatform::Windows, vulkan, radeons(cards));
        assert_eq!(
            found,
            Some(BuildCompute {
                on: ComputeOn::Gpu,
                why: None,
                switch: None,
                optional: switch(BuildKind::Rocm, "rocm-10.0"),
            }),
            "{cards} cards"
        );
    }
}

#[test]
fn rocm_is_not_offered_when_it_is_installed_or_there_is_no_amd_card_on_windows() {
    let rocm = build(BuildKind::Rocm, Some(Variant::Rocm));
    let installed = reading(&ProductPlatform::Windows, rocm, radeons(1));
    assert_eq!(installed.map(|found| found.optional), Some(None));
    let vulkan = build(BuildKind::Vulkan, Some(Variant::Vulkan));
    let nvidia = reading(&ProductPlatform::Windows, vulkan, rtx());
    assert_eq!(nvidia.map(|found| found.optional), Some(None));
    let linux = reading(&ProductPlatform::Linux, vulkan, radeons(1));
    assert_eq!(linux.map(|found| found.optional), Some(None));
}

#[test]
fn the_windows_rocm_build_that_finds_no_device_gets_its_own_reason() {
    let rocm = build(BuildKind::Rocm, Some(Variant::Rocm));
    let pc = TestPc {
        hardware: radeons(1),
        stack: stack(true, &[GpuVendor::Amd], &[]),
    };
    let found = decide(
        rocm,
        Some(&check(false)),
        &ProductPlatform::Windows,
        &pc.facts(),
        &[],
    );
    assert_eq!(
        found.map(|found| found.why),
        Some(Some(ProcessorWhy::RocmNotLoaded))
    );
}

#[test]
fn the_optional_build_is_on_the_wire_only_when_there_is_one() {
    let offered = BuildCompute {
        on: ComputeOn::Gpu,
        why: None,
        switch: None,
        optional: switch(BuildKind::Rocm, "rocm-10.0"),
    };
    assert_eq!(
        serde_json::to_value(offered).unwrap(),
        serde_json::json!({"on": "gpu", "optional": {"kind": "rocm", "variant": "rocm-10.0"}})
    );
    let without: BuildCompute = serde_json::from_str(r#"{"on": "gpu"}"#).unwrap();
    assert_eq!(without.optional, None);
}

/// Hosts with an NVIDIA card beside a discrete AMD card get no ROCm offer, with CUDA or Vulkan
/// installed; hosts without a card get none either.
#[test]
fn rocm_is_not_offered_beside_an_nvidia_card_or_without_a_card() {
    let mut mixed = rtx();
    mixed.gpu.extend(radeons(1).gpu);
    for installed in [
        build(BuildKind::Cuda, Some(Variant::Cuda13)),
        build(BuildKind::Vulkan, Some(Variant::Vulkan)),
    ] {
        let found = reading(&ProductPlatform::Windows, installed, mixed.clone());
        assert_eq!(found.map(|found| found.optional), Some(None));
    }
    let none = reading(
        &ProductPlatform::Windows,
        build(BuildKind::Cpu, Some(Variant::Cpu)),
        HardwareInventory::default(),
    );
    assert_eq!(none.map(|found| found.optional), Some(None));
}

/// A Windows install of the former pin (`b11960-cuda-13.4`) whose check found the card, on a PC
/// whose driver is of the CUDA 13.4 branch: the new pin would install Vulkan there, and the build
/// that runs on the card is still read as running on it, with nothing offered in its place.
#[test]
fn an_install_of_the_former_cuda_build_keeps_its_card_below_the_new_driver_floor() {
    let tmp = TempDir::new("compute-former-cuda");
    let cuda = tmp.join("b11960-cuda-13.4");
    tmp.write("b11960-cuda-13.4/ggml-cuda.dll", b"x");
    device_check::write(&cuda, &check(true)).unwrap();
    let mut hardware = rtx();
    hardware.gpu[0].driver = Some("618.55".into());
    let stack = stack(true, &NVIDIA, &[]);
    assert_eq!(
        installed(&cuda),
        Installed {
            kind: BuildKind::Cuda,
            variant: Some(Variant::Cuda13)
        }
    );
    assert_eq!(
        of(&cuda, &ProductPlatform::Windows, &hardware, &stack, &[]),
        Some(BuildCompute {
            on: ComputeOn::Gpu,
            why: None,
            switch: None,
            optional: None,
        })
    );
}
