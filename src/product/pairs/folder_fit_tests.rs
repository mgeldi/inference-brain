//! Whether this PC runs a model folder before it is downloaded: the estimate from the listing's
//! file sizes (`folder_fit`) is the verdict the daemon's memory check gives the same folder on the
//! disk, at the launch the adapter gives a row that states no option; a shipped candidate's
//! repository keeps its own measured placement. Synthetic PCs and files; nothing reaches the hub.

use super::folder_setup::{FolderBasis, FolderFit, folder_fit, folder_setup, shipped_folder};
use super::judge::{Pools, memory_of};
use crate::backend_kind::{BackendKind, edge0::FIT_EDGE0, fit_rules::FitRule};
use crate::backends::edge0::EDGE0_RESERVE_MIB;
use crate::launcher::fit::{folder, pack};
use crate::product::engine_recommendation::Machine;
use crate::product::{GpuDevice, HardwareInventory};
use crate::protocol::models::FitVerdict;
use crate::testkit::TempDir;

const MIB: u64 = 1_048_576;
const REPO: &str = "Edge0/Edge0-Test-NVFP4";
const SHIPPED: &str = "Edge0/Edge0-145B-q3k";
const MIRROR: &str = "someone/Edge0-145B-q3k-mirror";

fn pc(card_mib: Option<u64>, ram_mib: Option<u64>) -> HardwareInventory {
    HardwareInventory {
        memory_bytes: ram_mib.map(|mib| mib << 20),
        gpu: card_mib
            .map(|mib| GpuDevice {
                name: "NVIDIA GeForce RTX 5090".to_owned(),
                memory_mib: Some(mib),
                driver: None,
                compute_cap: None,
            })
            .into_iter()
            .collect(),
        ..HardwareInventory::default()
    }
}

/// The files the Edge0 rule weighs, with `experts` MiB of experts: path and size in bytes.
fn sizes(experts: u64) -> Vec<(&'static str, u64)> {
    vec![
        ("model-skeleton.gguf", 2 * MIB),
        ("dense.bin", MIB),
        ("latent_dense_q8.bin", MIB),
        ("latent_dense_q4.bin", MIB / 2),
        ("mtp/dense.bin", MIB / 4),
        ("mtp/experts.bin", MIB / 4),
        ("experts.bin", experts * MIB),
        ("ple-fp8.gguf", 3 * MIB),
    ]
}

/// The folder of `files` written below `temp`, as a start reads it.
fn on_disk(temp: &TempDir, files: &[(&str, u64)]) -> String {
    for (path, bytes) in files {
        let target = temp.join("folder").join(path);
        std::fs::create_dir_all(target.parent().expect("a folder")).expect("make the folder");
        std::fs::write(
            &target,
            vec![0_u8; usize::try_from(*bytes).expect("a small size")],
        )
        .expect("a file");
    }
    temp.join("folder").to_string_lossy().into_owned()
}

/// The command line `edge0-infer serve` gets for a row that states no option: the adapter's own
/// steady defaults (`backends::edge0::steady_defaults`) after the folder.
fn steady_command(folder: &str) -> Vec<String> {
    [
        "--model",
        folder,
        "--model-option",
        "du=q8",
        "--model-option",
        "ple-io=direct",
        "--strata-arg",
        "--vram-reserve-mib",
        "--strata-arg",
        &EDGE0_RESERVE_MIB.to_string(),
    ]
    .map(str::to_owned)
    .to_vec()
}

#[test]
fn the_estimate_is_the_reading_and_the_pack_verdict_of_the_same_folder_on_the_disk_and_more() {
    let FitRule::Folder(rule) = BackendKind::Edge0.capabilities().fit else {
        panic!("Edge0 is a folder engine");
    };
    assert_eq!(rule, FIT_EDGE0);
    // 4,100 MiB of memory leave 4 MiB of room for the resident arena (4 GiB are the engine's own
    // headroom), so the rule's static test passes a folder of 2 MiB of experts and not one of 8 MiB.
    // The estimate is that verdict and, beside it, the shipped entry's floor moved to the folder's
    // experts (51,200 MiB of memory for 38,220 MiB of experts, so 12,982 for 2): a PC that passes
    // only the static test is not told "fits".
    for (experts, hardware, verdict, runs) in [
        (2, pc(Some(12_000), Some(4_100)), FitVerdict::Gpu, false),
        (
            8,
            pc(Some(12_000), Some(4_100)),
            FitVerdict::DoesNotFit,
            false,
        ),
        (2, pc(Some(12_000), Some(20_000)), FitVerdict::Gpu, true),
    ] {
        let temp = TempDir::new("folder-fit-disk");
        let files = sizes(experts);
        let folder_path = on_disk(&temp, &files);

        // what a start reads off the disk
        let read = folder::read(rule, &steady_command(&folder_path)).expect("a complete folder");
        // what the tab reads off the listing
        let size_of = |file: &str| {
            files
                .iter()
                .find(|(path, _)| *path == file)
                .map(|(_, bytes)| *bytes)
        };
        let estimated =
            folder::steady_reading(rule, EDGE0_RESERVE_MIB, size_of).expect("the sizes");
        assert_eq!(
            estimated, read,
            "{experts} MiB of experts: the same reading of the folder"
        );

        let pools = Pools::of(&Machine::of(&hardware));
        let memory = memory_of(pools.card_mib.expect("a card"), pools.ram_mib);
        let figures = folder::figures_of(rule, read, 131_072);
        assert_eq!(
            pack::verdict(figures, &memory),
            verdict,
            "{experts} MiB of experts"
        );
        let fit = folder_fit(REPO, &hardware, size_of);
        assert_eq!(
            fit,
            FolderFit {
                runs: Some(runs),
                basis: FolderBasis::Estimated
            },
            "{experts} MiB of experts, {:?} MiB of memory",
            pools.ram_mib
        );
    }
}

#[test]
fn a_folder_with_a_file_the_rule_weighs_missing_or_a_pc_with_no_memory_has_no_estimate() {
    let files = sizes(2);
    let size_of = |file: &str| {
        files
            .iter()
            .find(|(path, _)| *path == file)
            .map(|(_, bytes)| *bytes)
    };
    let hardware = pc(Some(12_000), Some(20_000));
    assert_eq!(folder_fit(REPO, &hardware, size_of).runs, Some(true));
    for missing in [
        "model-skeleton.gguf",
        "dense.bin",
        "latent_dense_q8.bin",
        "mtp/dense.bin",
        "mtp/experts.bin",
        "experts.bin",
        "ple-fp8.gguf",
    ] {
        let without = |file: &str| (file != missing).then(|| size_of(file)).flatten();
        assert_eq!(
            folder_fit(REPO, &hardware, without),
            FolderFit::UNKNOWN,
            "{missing}"
        );
    }
    for stated in [pc(None, Some(4_100)), pc(Some(12_000), None)] {
        assert_eq!(folder_fit(REPO, &stated, size_of), FolderFit::UNKNOWN);
    }
}

#[test]
fn the_shipped_repository_keeps_the_candidates_own_placement_whatever_the_listing_says() {
    let rig = pc(Some(32_607), Some(93_184));
    // no size is known at all: the measured placement needs none
    let fit = folder_fit("Edge0/Edge0-145B-q3k", &rig, |_| None);
    assert_eq!(fit.basis, FolderBasis::Measured);
    assert_eq!(fit.runs, Some(true));
    assert_eq!(
        fit.runs,
        folder_setup("Edge0/Edge0-145B-q3k", &rig)
            .expect("the shipped entry")
            .runs
    );
    let small = folder_fit(
        "edge0/edge0-145b-q3k",
        &pc(Some(8_192), Some(16_384)),
        |_| None,
    );
    assert_eq!(
        (small.runs, small.basis),
        (Some(false), FolderBasis::Measured)
    );
    let unstated = folder_fit("Edge0/Edge0-145B-q3k", &pc(None, Some(93_184)), |_| None);
    assert_eq!(
        (unstated.runs, unstated.basis),
        (None, FolderBasis::Measured)
    );
}

/// The path and size of every file of the shipped Q3_K folder, as its curated entry states them.
fn shipped_sizes() -> Vec<(String, u64)> {
    let offer = shipped_folder(SHIPPED).expect("the shipped entry");
    std::iter::once((offer.file.clone(), offer.size_bytes.expect("a size")))
        .chain(offer.extra.iter().map(|x| (x.file.clone(), x.size_bytes)))
        .collect()
}

#[test]
fn a_folder_with_the_shipped_entrys_files_is_not_judged_more_kindly_than_the_entry() {
    let files = shipped_sizes();
    let size_of = |file: &str| {
        files
            .iter()
            .find(|(path, _)| path == file)
            .map(|(_, bytes)| *bytes)
    };
    // a mirror of the shipped folder: the same files, another repository, so the estimate judges it
    let runs = |repo: &str, ram: u64| folder_fit(repo, &pc(Some(32_607), Some(ram)), size_of);
    // The Pack rule alone passes this PC (38,220 MiB of experts and 4 GiB of headroom fit in 48,600
    // MiB), but the engine's own process is beyond the arena (45,470 MiB resident were measured)
    // and the shipped floor is 51,200 MiB.
    assert_eq!(runs(MIRROR, 48_600).runs, Some(false));
    assert_eq!(runs(MIRROR, 51_199).runs, Some(false));
    assert_eq!(runs(MIRROR, 51_200).runs, Some(true));
    assert_eq!(runs(MIRROR, 93_184).runs, Some(true));
    // and wherever the mirror is told "fits", the shipped entry places too
    for ram in (16_384..=98_304).step_by(1_024) {
        let mirror = runs(MIRROR, ram);
        assert_eq!(mirror.basis, FolderBasis::Estimated);
        if mirror.runs == Some(true) {
            assert_eq!(runs(SHIPPED, ram).runs, Some(true), "{ram} MiB of memory");
        }
    }
}

#[test]
fn the_floor_moves_with_the_experts_of_the_folder() {
    // NVFP4's experts are 45,360 MiB: 7,140 more than the shipped Q3_K's, so the floor is 58,340.
    let files = [
        ("model-skeleton.gguf", 2 * MIB),
        ("dense.bin", MIB),
        ("latent_dense_q8.bin", MIB),
        ("mtp/dense.bin", MIB / 4),
        ("mtp/experts.bin", MIB / 4),
        ("experts.bin", 45_360 * MIB),
        ("ple-fp8.gguf", 3 * MIB),
    ];
    let size_of = |file: &str| {
        files
            .iter()
            .find(|(path, _)| *path == file)
            .map(|(_, bytes)| *bytes)
    };
    let runs = |ram: u64| folder_fit(MIRROR, &pc(Some(32_607), Some(ram)), size_of).runs;
    assert_eq!(runs(58_339), Some(false));
    assert_eq!(runs(58_340), Some(true));
}
