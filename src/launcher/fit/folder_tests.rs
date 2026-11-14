//! The Folder rule (Edge0): the launch's words read off its command, the folder's files weighed,
//! and the Pack rule's verdict over them.
//!
//! The reading is tested on a synthetic folder of small files; the verdicts on the figures of the
//! released 145B Q3_K folder (revision 00f91ca: skeleton 5,991,569,248 B, dense layers 1,538,625,024,
//! D/U q8 3,743,416,320 and q4 1,981,808,640, MTP 707,788,800 + 116,099,072, experts 40,076,574,720,
//! table 51,200,246,112), handed to the rule as a reading.

use super::folder::{self, FolderReading};
use super::pack;
use super::tests::machine;
use crate::backend_kind::edge0::FIT_EDGE0;
use crate::backend_kind::fit_rules::{ExpertHold, PleIo};
use crate::launcher::fit::flags::PlanFlags;
use crate::launcher::preflight::{Holding, LaunchFacts, MemoryFacts};
use crate::protocol::models::FitVerdict;
use crate::testkit::TempDir;

const MIB: u64 = 1_048_576;

fn args(folder: &str, extra: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = ["serve", "--model", folder, "--context", "65536"]
        .iter()
        .map(ToString::to_string)
        .collect();
    args.extend(extra.iter().map(ToString::to_string));
    args
}

/// A folder of every part, each file `n` KiB so the sums are distinct.
fn folder() -> TempDir {
    let temp = TempDir::new("fit-folder");
    for (file, kib) in [
        ("model-skeleton.gguf", 1),
        ("dense.bin", 2),
        ("latent_dense_q8.bin", 4),
        ("latent_dense_q4.bin", 8),
        ("mtp/dense.bin", 16),
        ("mtp/experts.bin", 32),
        ("experts.bin", 64),
        ("ple-fp8.gguf", 128),
    ] {
        temp.write(file, &vec![0_u8; kib * 1024]);
    }
    temp
}

#[test]
fn a_launch_reads_its_files_and_the_engine_words_inside_strata_arg() {
    let temp = folder();
    let root = temp.path().display().to_string();
    let reading = folder::read(
        FIT_EDGE0,
        &args(
            &root,
            &[
                "--model-option",
                "du=q8",
                "--model-option",
                "ple-io=direct",
                "--strata-arg",
                "--vram-reserve-mib",
                "--strata-arg",
                "2048",
            ],
        ),
    )
    .expect("the folder is complete");
    assert_eq!(reading.card_bytes, (1 + 2 + 4) * 1024);
    assert_eq!(reading.draft_bytes, (16 + 32) * 1024);
    assert_eq!(reading.expert_bytes, 64 * 1024);
    assert_eq!(reading.table_bytes, 128 * 1024);
    assert_eq!(reading.table, Some(PleIo::Direct));
    assert_eq!(reading.reserve_mib, Some(2048));
    assert_eq!(reading.kv_resident, None);
    assert_eq!(reading.hold, Some(ExpertHold::Arena));
}

#[test]
fn the_last_option_counts_and_q4_picks_its_own_projection_file() {
    let temp = folder();
    let root = temp.path().display().to_string();
    let reading = folder::read(
        FIT_EDGE0,
        &args(
            &root,
            &[
                "--model-option",
                "du=q8",
                "--model-option=du=q4",
                "--model-option",
                "ple-io=ram",
                "--strata-arg",
                "--kv-resident",
                "--strata-arg",
                "32768",
                "--strata-arg",
                "--mmap-experts",
            ],
        ),
    )
    .expect("the folder is complete");
    assert_eq!(reading.card_bytes, (1 + 2 + 8) * 1024);
    assert_eq!(reading.table, Some(PleIo::Ram));
    assert_eq!(reading.reserve_mib, None, "no reserve stated");
    assert_eq!(reading.kv_resident, Some(32_768));
    assert_eq!(reading.hold, Some(ExpertHold::FileCache));
}

#[test]
fn a_missing_file_an_unknown_word_or_a_relative_folder_reads_nothing() {
    let temp = folder();
    let root = temp.path().display().to_string();
    assert_eq!(
        folder::read(FIT_EDGE0, &args(&root, &["--model-option", "du=q2"])),
        None,
        "a D/U word the rule does not know"
    );
    assert_eq!(
        folder::read(FIT_EDGE0, &args("Edge0-145B-q3k", &[])),
        None,
        "a relative folder"
    );
    std::fs::remove_file(temp.join("latent_dense_q8.bin")).unwrap();
    assert_eq!(
        folder::read(FIT_EDGE0, &args(&root, &[])),
        None,
        "the default D/U file is missing"
    );
}

/// The released folder at the start profile of a 32 GB card: du=q8, ple-io=direct, reserve 2048.
fn released(table: PleIo, hold: ExpertHold) -> FolderReading {
    FolderReading {
        card_bytes: 5_991_569_248 + 1_538_625_024 + 3_743_416_320,
        draft_bytes: 707_788_800 + 116_099_072,
        expert_bytes: 40_076_574_720,
        table_bytes: 51_200_246_112,
        table: Some(table),
        reserve_mib: Some(2_048),
        kv_resident: None,
        hold: Some(hold),
    }
}

fn facts(reading: FolderReading, tokens: u64) -> LaunchFacts {
    LaunchFacts {
        tokens,
        copies: 1,
        sequences: 1,
        flags: PlanFlags {
            folder: Some(reading),
            ..PlanFlags::default()
        },
        ..LaunchFacts::default()
    }
}

/// A card of `card` MiB, emptied, and `ram` MiB of system memory.
fn host(card: u64, ram: u64) -> MemoryFacts {
    machine(Some(card), Some(card), Holding::Absent, Some(ram))
}

#[test]
fn the_start_profile_places_the_experts_over_a_32_gb_card_and_96_gb_of_ram() {
    let figures = folder::figures(
        FIT_EDGE0,
        &facts(released(PleIo::Direct, ExpertHold::Arena), 65_536),
    )
    .expect("a reading has figures");
    assert_eq!(figures.dense_mib, Some(10_751));
    assert_eq!(figures.expert_mib, Some(40_076_574_720 / MIB));
    assert_eq!(figures.draft_mib, Some(785));
    assert_eq!(figures.kv_window_mib, Some(792 + FIT_EDGE0.state_mib));
    let rtx_5090 = host(32_607, 97_920);
    assert_eq!(pack::verdict(figures, &rtx_5090), FitVerdict::SystemMemory);
    let on_card = pack::card_holds_mib(figures, &rtx_5090).expect("placed");
    assert!(
        (28_000..=32_607).contains(&on_card),
        "the engine fills the card with experts: {on_card}"
    );
}

#[test]
fn a_small_card_or_too_little_ram_is_judged_too_small() {
    let figures = folder::figures(
        FIT_EDGE0,
        &facts(released(PleIo::Direct, ExpertHold::Arena), 65_536),
    )
    .unwrap();
    assert_eq!(
        pack::verdict(figures, &host(12_288, 97_920)),
        FitVerdict::DoesNotFit,
        "a 12 GB card does not hold the dense part, the KV and the draft head"
    );
    assert_eq!(
        pack::verdict(figures, &host(32_607, 32_768)),
        FitVerdict::DoesNotFit,
        "32 GB of RAM do not hold the resident arena of the experts"
    );
}

#[test]
fn ple_io_ram_locks_the_table_beside_the_arena() {
    let figures = folder::figures(
        FIT_EDGE0,
        &facts(released(PleIo::Ram, ExpertHold::Arena), 65_536),
    )
    .unwrap();
    assert_eq!(
        pack::verdict(figures, &host(32_607, 65_536)),
        FitVerdict::DoesNotFit,
        "64 GB hold the arena or the table, not both"
    );
    assert_eq!(
        pack::verdict(figures, &host(32_607, 97_920)),
        FitVerdict::SystemMemory,
        "96 GB hold both"
    );
}

#[test]
fn a_launch_with_no_reading_has_no_figures() {
    assert_eq!(folder::figures(FIT_EDGE0, &LaunchFacts::default()), None);
}
