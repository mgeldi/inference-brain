//! The choice of a llama.cpp build as a table: every row is a PC (its cards and drivers, what its
//! libraries offer) and the build and the reason it gets.
use super::*;
use crate::product::gpu_facts::ComputeCap;
use crate::product::types::GpuDevice;

const RTX: &str = "NVIDIA GeForce RTX 5090";
const RADEON: &str = "AMD Radeon RX 7900 XTX";
const ARC: &str = "Intel Arc A770";
/// The name the `sysfs` reader writes for the Navi 31 card its PCI row names: one row covers the
/// whole family, so the name carries all of it.
const RADEON_SYSFS: &str = "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M";

fn card(name: &str, driver: Option<&str>) -> GpuDevice {
    GpuDevice {
        name: name.to_owned(),
        memory_mib: Some(24_576),
        driver: driver.map(str::to_owned),
        compute_cap: None,
    }
}

/// A card with the compute capability `nvidia-smi` states for it.
fn card_cap(name: &str, driver: &str, major: u8, minor: u8) -> GpuDevice {
    GpuDevice {
        compute_cap: Some(ComputeCap::new(major, minor)),
        ..card(name, Some(driver))
    }
}

fn stack(loader: bool, drivers: &[GpuVendor], cuda: &[u32]) -> GpuStack {
    stack_of(loader, drivers, cuda, CudaRuntime::Fits)
}

/// The same PC, whose CUDA runtimes state a version the build would not load.
fn stack_old(loader: bool, drivers: &[GpuVendor], cuda: &[u32]) -> GpuStack {
    stack_of(loader, drivers, cuda, CudaRuntime::Old)
}

fn stack_of(loader: bool, drivers: &[GpuVendor], cuda: &[u32], state: CudaRuntime) -> GpuStack {
    GpuStack {
        vulkan_loader: loader,
        vulkan_drivers: drivers.to_vec(),
        cuda_runtimes: cuda.iter().map(|&major| (major, state)).collect(),
    }
}

fn pc(cards: Vec<GpuDevice>, stack: GpuStack) -> TestPc {
    TestPc {
        hardware: HardwareInventory {
            gpu: cards,
            ..HardwareInventory::default()
        },
        stack,
    }
}

const ALL: [GpuVendor; 3] = [GpuVendor::Nvidia, GpuVendor::Amd, GpuVendor::Intel];

/// One row of the table.
struct Row {
    what: &'static str,
    platform: ProductPlatform,
    cards: Vec<GpuDevice>,
    stack: GpuStack,
    expected: (Variant, BuildWhy),
}

fn linux(
    what: &'static str,
    cards: Vec<GpuDevice>,
    stack: GpuStack,
    expected: (Variant, BuildWhy),
) -> Row {
    Row {
        what,
        platform: ProductPlatform::Linux,
        cards,
        stack,
        expected,
    }
}

fn windows(
    what: &'static str,
    cards: Vec<GpuDevice>,
    stack: GpuStack,
    expected: (Variant, BuildWhy),
) -> Row {
    Row {
        platform: ProductPlatform::Windows,
        ..linux(what, cards, stack, expected)
    }
}

fn linux_rows() -> Vec<Row> {
    use BuildWhy::*;
    let nvidia = |driver: &str| vec![card(RTX, Some(driver))];
    vec![
        linux(
            "no card, whatever the libraries",
            vec![],
            stack(true, &ALL, &[12, 13]),
            (Variant::Cpu, NoCard),
        ),
        linux(
            "a card of a maker the product has no build for",
            vec![card("Apple M2", None)],
            stack(true, &ALL, &[13]),
            (Variant::Cpu, NoCard),
        ),
        linux(
            "NVIDIA with the newest runtime and driver",
            nvidia("615.78.08"),
            stack(true, &ALL, &[13]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "NVIDIA with both runtimes takes the newer",
            nvidia("615.78.08"),
            stack(true, &ALL, &[12, 13]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "NVIDIA CUDA 13 needs a 580 driver, 12 takes a 575",
            nvidia("575.64"),
            stack(true, &ALL, &[12, 13]),
            (Variant::Cuda12, NvidiaCuda),
        ),
        linux(
            "NVIDIA with only CUDA 12",
            nvidia("550.54.14"),
            stack(true, &ALL, &[12]),
            (Variant::Cuda12, NvidiaCuda),
        ),
        linux(
            "NVIDIA at the floor of CUDA 13",
            nvidia("580.0"),
            stack(true, &ALL, &[13]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "NVIDIA at the floor of CUDA 12",
            nvidia("525.60.13"),
            stack(true, &ALL, &[12]),
            (Variant::Cuda12, NvidiaCuda),
        ),
        linux(
            "NVIDIA driver below CUDA 13's floor, only CUDA 13 there",
            nvidia("575.64"),
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaOldDriver),
        ),
        linux(
            "NVIDIA driver below every floor",
            nvidia("470.0"),
            stack(true, &ALL, &[12, 13]),
            (Variant::Vulkan, NvidiaOldDriver),
        ),
        linux(
            "NVIDIA that states no driver: no guess, and the words say so, not that it is too old",
            vec![card(RTX, None)],
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaDriverUnknown),
        ),
        linux(
            "NVIDIA with a driver that is no number",
            nvidia("unknown"),
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaDriverUnknown),
        ),
        linux(
            "one of two NVIDIA cards states no driver",
            vec![card(RTX, Some("615.1")), card(RTX, None)],
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaDriverUnknown),
        ),
        linux(
            "a driver nobody can read and no CUDA runtime: the missing runtime is the reason",
            vec![card(RTX, None)],
            stack(true, &ALL, &[]),
            (Variant::Vulkan, NvidiaNoCuda),
        ),
        linux(
            "a driver that is too old and one nobody can read: the unreadable one is said",
            vec![card(RTX, Some("470.1")), card(RTX, None)],
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaDriverUnknown),
        ),
        linux(
            "two NVIDIA cards judged by the older driver",
            vec![card(RTX, Some("615.1")), card(RTX, Some("570.1"))],
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaOldDriver),
        ),
        linux(
            "NVIDIA without a CUDA runtime, Vulkan there",
            nvidia("615.78.08"),
            stack(true, &ALL, &[]),
            (Variant::Vulkan, NvidiaNoCuda),
        ),
        linux(
            "NVIDIA whose CUDA runtime is older than the build links against, Vulkan there",
            nvidia("615.78.08"),
            stack_old(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaOldCuda),
        ),
        linux(
            "NVIDIA with only the older build's runtime, and it older still",
            nvidia("615.78.08"),
            stack_old(true, &ALL, &[12]),
            (Variant::Vulkan, NvidiaOldCuda),
        ),
        linux(
            "two runtimes, the newer new and the older old: the newer is taken",
            nvidia("615.78.08"),
            GpuStack {
                vulkan_loader: true,
                vulkan_drivers: ALL.to_vec(),
                cuda_runtimes: vec![(12, CudaRuntime::Old), (13, CudaRuntime::Fits)],
            },
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "two runtimes, the newer old and the older new: the older is taken",
            nvidia("575.64"),
            GpuStack {
                vulkan_loader: true,
                vulkan_drivers: ALL.to_vec(),
                cuda_runtimes: vec![(12, CudaRuntime::Fits), (13, CudaRuntime::Old)],
            },
            (Variant::Cuda12, NvidiaCuda),
        ),
        linux(
            "the newer runtime new but the driver too old, the older old: the old driver is said",
            nvidia("575.64"),
            GpuStack {
                vulkan_loader: true,
                vulkan_drivers: ALL.to_vec(),
                cuda_runtimes: vec![(12, CudaRuntime::Old), (13, CudaRuntime::Fits)],
            },
            (Variant::Vulkan, NvidiaOldDriver),
        ),
        linux(
            "NVIDIA, no CUDA, Vulkan without a driver for it",
            nvidia("615.78.08"),
            stack(true, &[GpuVendor::Amd], &[]),
            (Variant::Cpu, NoVulkanDriver),
        ),
        linux(
            "NVIDIA, no CUDA, no Vulkan loader",
            nvidia("615.78.08"),
            stack(false, &[], &[]),
            (Variant::Cpu, NoVulkanLibrary),
        ),
        linux(
            "the loader is missing though the drivers are there",
            nvidia("615.78.08"),
            stack(false, &ALL, &[]),
            (Variant::Cpu, NoVulkanLibrary),
        ),
        linux(
            "AMD with loader and driver",
            vec![card(RADEON, None)],
            stack(true, &ALL, &[]),
            (Variant::Vulkan, CardVulkan),
        ),
        linux(
            "AMD and a CUDA runtime on the PC",
            vec![card(RADEON, None)],
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, CardVulkan),
        ),
        linux(
            "AMD with only NVIDIA's driver for Vulkan",
            vec![card(RADEON, None)],
            stack(true, &[GpuVendor::Nvidia], &[]),
            (Variant::Cpu, NoVulkanDriver),
        ),
        linux(
            "AMD without the loader",
            vec![card(RADEON, None)],
            stack(false, &[], &[]),
            (Variant::Cpu, NoVulkanLibrary),
        ),
        linux(
            "Intel with loader and driver",
            vec![card(ARC, None)],
            stack(true, &[GpuVendor::Intel], &[]),
            (Variant::Vulkan, CardVulkan),
        ),
        linux(
            "the AMD name the sysfs reader writes, loader and driver there",
            vec![card(RADEON_SYSFS, None)],
            stack(true, &[GpuVendor::Amd], &[]),
            (Variant::Vulkan, CardVulkan),
        ),
        linux(
            "the AMD name of a card no PCI database named",
            vec![card("AMD graphics card 0x744c", None)],
            stack(true, &[GpuVendor::Amd], &[]),
            (Variant::Vulkan, CardVulkan),
        ),
        linux(
            "the Intel name the sysfs reader writes, without the loader",
            vec![card(ARC, None)],
            stack(false, &[], &[]),
            (Variant::Cpu, NoVulkanLibrary),
        ),
        linux(
            "the Intel name of a card no PCI database named",
            vec![card("Intel graphics card 0x56a0", None)],
            stack(true, &[GpuVendor::Intel], &[]),
            (Variant::Vulkan, CardVulkan),
        ),
        linux(
            "a Pascal card (6.1) with both runtimes takes the build that has kernels for it",
            vec![card_cap("NVIDIA GeForce GTX 1080", "590.44", 6, 1)],
            stack(true, &ALL, &[12, 13]),
            (Variant::Cuda12, NvidiaCuda),
        ),
        linux(
            "a Pascal card with only the CUDA 13 runtime goes to Vulkan",
            vec![card_cap("NVIDIA GeForce GTX 1080", "590.44", 6, 1)],
            stack(true, &ALL, &[13]),
            (Variant::Vulkan, NvidiaOldCard),
        ),
        linux(
            "a Turing card (7.5) is the first CUDA 13 has kernels for",
            vec![card_cap("NVIDIA GeForce RTX 2080", "590.44", 7, 5)],
            stack(true, &ALL, &[13]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "a Blackwell card (12.0)",
            vec![card_cap(RTX, "615.78.08", 12, 0)],
            stack(true, &ALL, &[13]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "a card too old for CUDA 13 and no Vulkan loader",
            vec![card_cap("NVIDIA GeForce GTX 1080", "590.44", 6, 1)],
            stack(false, &[], &[13]),
            (Variant::Cpu, NoVulkanLibrary),
        ),
        linux(
            "a card that states no capability is not judged by one",
            vec![card(RTX, Some("590.44"))],
            stack(true, &ALL, &[13]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "NVIDIA and AMD: the NVIDIA card decides",
            vec![card(RTX, Some("615.1")), card(RADEON, None)],
            stack(true, &ALL, &[13]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        linux(
            "NVIDIA and AMD without CUDA: Vulkan drives both",
            vec![card(RTX, Some("615.1")), card(RADEON, None)],
            stack(true, &ALL, &[]),
            (Variant::Vulkan, NvidiaNoCuda),
        ),
    ]
}

fn windows_rows() -> Vec<Row> {
    use BuildWhy::*;
    vec![
        windows(
            "no card",
            vec![],
            stack(true, &ALL, &[]),
            (Variant::Cpu, NoCard),
        ),
        windows(
            "NVIDIA takes CUDA with the runtime supplied by the plan",
            vec![card(RTX, Some("621.14"))],
            stack(false, &[], &[]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        windows(
            "AMD takes Vulkan",
            vec![card(RADEON, None)],
            stack(true, &ALL, &[]),
            (Variant::Vulkan, AmdVulkan),
        ),
        windows(
            "Intel keeps the plain reason",
            vec![card(ARC, None)],
            stack(true, &[GpuVendor::Intel], &[]),
            (Variant::Vulkan, CardVulkan),
        ),
        windows(
            "NVIDIA and AMD together take CUDA for the NVIDIA card",
            vec![card(RTX, Some("621.14")), card(RADEON, None)],
            stack(true, &ALL, &[]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        windows(
            "NVIDIA at the floor of the CUDA 13.5 branch",
            vec![card(RTX, Some("620.00"))],
            stack(true, &ALL, &[]),
            (Variant::Cuda13, NvidiaCuda),
        ),
        windows(
            "NVIDIA on a driver of the CUDA 13.4 branch: Vulkan, and the driver is said",
            vec![card(RTX, Some("618.55"))],
            stack(true, &ALL, &[]),
            (Variant::Vulkan, NvidiaOldDriver),
        ),
        windows(
            "NVIDIA with an old driver and AMD keep the NVIDIA reason",
            vec![card(RTX, Some("619.99")), card(RADEON, None)],
            stack(true, &ALL, &[]),
            (Variant::Vulkan, NvidiaOldDriver),
        ),
        windows(
            "two discrete AMD cards take Vulkan, once",
            vec![card(RADEON, None), card(RADEON, None)],
            stack(true, &ALL, &[]),
            (Variant::Vulkan, AmdVulkan),
        ),
        windows(
            "an old driver and no Vulkan loader",
            vec![card(RTX, Some("614.90"))],
            stack(false, &[], &[]),
            (Variant::Cpu, NoVulkanLibrary),
        ),
    ]
}

#[test]
fn the_build_follows_the_cards_and_the_libraries_of_the_pc() {
    for row in linux_rows().into_iter().chain(windows_rows()) {
        let pc = pc(row.cards, row.stack);
        let chosen = choose(&row.platform, &pc.facts());
        assert_eq!(
            (chosen.variant, chosen.why),
            row.expected,
            "{} ({:?})",
            row.what,
            row.platform
        );
    }
}

/// The ROCm offer exists exactly where the build chosen for the PC is the Vulkan one for AMD
/// cards: never beside CUDA or the NVIDIA reasons, never on Linux, never without a card.
#[test]
fn rocm_is_offered_only_where_the_chosen_build_is_amd_vulkan() {
    for row in linux_rows().into_iter().chain(windows_rows()) {
        let pc = pc(row.cards, row.stack);
        let offered = opt_in(&row.platform, &pc.facts());
        let expected = (row.expected.1 == BuildWhy::AmdVulkan).then_some(Variant::Rocm);
        assert_eq!(offered, expected, "{} ({:?})", row.what, row.platform);
    }
}

/// The graphics of an AMD processor are no card: a PC with only those has no card, and one with an
/// NVIDIA card as well keeps CUDA and gets no ROCm offer.
#[test]
fn amd_processor_graphics_count_for_neither_the_choice_nor_the_offer() {
    let apu = [crate::platform::machine::DisplayAdapter {
        name: "AMD Radeon(TM) Graphics".into(),
        hardware_id: r"PCI\VEN_1002&DEV_13C0".into(),
        memory_bytes: Some(2 << 30),
    }];
    let alone = pc(
        crate::product::gpu_adapters::amd_cards(&apu),
        stack(true, &ALL, &[]),
    );
    let chosen = choose(&ProductPlatform::Windows, &alone.facts());
    assert_eq!(
        (chosen.variant, chosen.why),
        (Variant::Cpu, BuildWhy::NoCard)
    );
    assert_eq!(opt_in(&ProductPlatform::Windows, &alone.facts()), None);
    let mut cards = vec![card(RTX, Some("621.14"))];
    cards.extend(crate::product::gpu_adapters::amd_cards(&apu));
    let beside = pc(cards, stack(true, &ALL, &[]));
    assert_eq!(opt_in(&ProductPlatform::Windows, &beside.facts()), None);
}

/// This PC: an RTX 5090 and the graphics of an AMD processor, as the registry lists them. The
/// classification drops the processor's graphics, so the choice stays CUDA with its own reason.
#[test]
fn an_nvidia_pc_with_amd_processor_graphics_keeps_cuda() {
    let adapter = |name: &str, id: &str, bytes: u64| crate::platform::machine::DisplayAdapter {
        name: name.into(),
        hardware_id: id.into(),
        memory_bytes: Some(bytes),
    };
    let listed = [
        adapter(
            "NVIDIA GeForce RTX 5090",
            r"pci\ven_10de&dev_2b85",
            32 << 30,
        ),
        adapter("AMD Radeon(TM) Graphics", r"PCI\VEN_1002&DEV_13C0", 2 << 30),
    ];
    let mut cards = vec![card(RTX, Some("621.14"))];
    cards.extend(crate::product::gpu_adapters::amd_cards(&listed));
    assert_eq!(cards.len(), 1);
    let pc = pc(cards, stack(true, &ALL, &[]));
    let chosen = choose(&ProductPlatform::Windows, &pc.facts());
    assert_eq!(
        (chosen.variant, chosen.why),
        (Variant::Cuda13, BuildWhy::NvidiaCuda)
    );
}

/// Offered, untested (no AMD hardware): a Strix Halo alone, with 96 GiB assigned to its graphics,
/// is listed as the card (`processor_graphics::settle`) and takes Vulkan, and ROCm is offered.
#[test]
fn amd_processor_graphics_with_a_large_share_alone_take_vulkan() {
    let apu = [crate::platform::machine::DisplayAdapter {
        name: "AMD Radeon(TM) 8060S Graphics".into(),
        hardware_id: r"PCI\VEN_1002&DEV_1586".into(),
        memory_bytes: Some(96 << 30),
    }];
    let listed = crate::product::processor_graphics::settle(
        crate::product::gpu_adapters::amd_cards(&apu),
        crate::product::gpu_adapters::amd_processor_graphics(&apu),
    );
    assert!(listed.processor_graphics);
    let pc = pc(listed.gpu, stack(true, &ALL, &[]));
    let chosen = choose(&ProductPlatform::Windows, &pc.facts());
    assert_eq!(
        (chosen.variant, chosen.why),
        (Variant::Vulkan, BuildWhy::AmdVulkan)
    );
}

#[test]
fn every_choice_names_a_kind_of_build_the_window_has_words_for() {
    let kinds = [
        (Variant::Cpu, BuildKind::Cpu, "cpu"),
        (Variant::Vulkan, BuildKind::Vulkan, "vulkan"),
        (Variant::Cuda12, BuildKind::Cuda, "cuda-12.8"),
        (Variant::Cuda13, BuildKind::Cuda, "cuda-13.5"),
        (Variant::Rocm, BuildKind::Rocm, "rocm-10.0"),
    ];
    for (variant, kind, key) in kinds {
        assert_eq!(variant.kind(), kind);
        assert_eq!(variant.key(), key);
        assert_eq!(Variant::from_key(key), Some(variant));
    }
}

/// The key the CUDA 13 build had up to `b11960` names the folder of every install made then
/// (`b11960-cuda-13.4`): it still reads as that build, and no build is given it any more.
#[test]
fn the_former_key_of_the_cuda_13_build_still_names_it() {
    assert_eq!(Variant::from_key("cuda-13.4"), Some(Variant::Cuda13));
    assert_eq!(Variant::Cuda13.key(), "cuda-13.5");
    assert_eq!(
        Variant::from_key("cuda-13.3"),
        None,
        "only the keys a pin wrote"
    );
}
