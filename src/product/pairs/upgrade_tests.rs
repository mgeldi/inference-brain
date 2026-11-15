//! The product's row of a prepared candidate that the candidate has moved past (`upgrade`): Swift
//! 1.5 IQ3_S set up before its draft layers, or with draft layers whose folder is not there.

use super::synthetic::{catalog_row, shipped_offer};
use super::upgrade::{behind, merged_args, row_args, upgrade_of};
use crate::product::types::ModelSummary;
use crate::testkit::TempDir;

const SWIFT: &str = "strata-swift-1-5-iq3-s";

fn swift_row(key: &str, args: &[String]) -> ModelSummary {
    let offer = shipped_offer(SWIFT);
    ModelSummary {
        backend: "strata".to_owned(),
        fields: serde_json::json!({ "args": args }),
        ..catalog_row(key, &offer.repo, &offer.file, true)
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn a_row_set_up_before_the_draft_layers_is_behind_and_gets_only_what_it_lacks() {
    let temp = TempDir::new("upgrade-before-mtp");
    let pack = temp.join("m.prepared/pack").display().to_string();
    for member in ["index.txt", "dense.bin", "native_experts.txt"] {
        temp.write(format!("m.prepared/pack/{member}"), b"pack");
    }
    let before = strings(&[
        "--pack",
        &pack,
        "--expert-cache",
        "auto",
        "--prefill",
        "auto",
        "--spec",
        "4",
        "--kv",
        "int8",
        "--vram-reserve-mib",
        "3000",
    ]);
    std::fs::create_dir_all(&pack).unwrap();
    let offer = shipped_offer(SWIFT);
    assert!(behind(&swift_row(SWIFT, &before), offer), "no --mtp");
    assert!(behind(&swift_row(&format!("{SWIFT}-2"), &before), offer));
    assert!(
        !behind(&swift_row("my-own-swift", &before), offer),
        "a row of the person's own is never touched"
    );

    let rt = temp.join("m.prepared/mtp/rt").display().to_string();
    let wanted = strings(&[
        "--pack",
        &pack,
        "--expert-cache",
        "auto",
        "--prefill",
        "auto",
        "--spec",
        "4",
        "--spec-min-p",
        "0.5",
        "--mtp",
        &rt,
        "--kv",
        "int8",
        "--vram-reserve-mib",
        "2037",
    ]);
    let merged = merged_args(&before, &wanted);
    assert_eq!(
        &merged[..before.len()],
        before.as_slice(),
        "its own values stay"
    );
    assert_eq!(
        &merged[before.len()..],
        strings(&["--spec-min-p", "0.5", "--mtp", &rt]).as_slice()
    );

    // With every switch but a draft folder that is not there, it is still behind (the optional
    // steps failed); once the folder is there, it is current.
    let row = swift_row(SWIFT, &merged);
    assert_eq!(row_args(&row), merged);
    assert!(behind(&row, offer));
    std::fs::create_dir_all(&rt).unwrap();
    assert!(
        behind(&row, offer),
        "an empty folder is not the draft layers"
    );
    for member in ["dense.txt", "dense.bin", "experts.bin"] {
        std::fs::write(std::path::Path::new(&rt).join(member), b"layer").unwrap();
    }
    assert!(
        behind(&row, offer),
        "one file missing (draft_vocab.bin): the start leaves --mtp off, so the setup is offered"
    );
    std::fs::write(std::path::Path::new(&rt).join("draft_vocab.bin"), b"ids").unwrap();
    assert!(!behind(&row, offer));
}

#[test]
fn a_candidate_that_prepares_nothing_has_no_row_behind() {
    let offer = shipped_offer("qwen3-8b");
    let row = ModelSummary {
        fields: serde_json::json!({ "args": [] }),
        ..catalog_row("qwen3-8b", &offer.repo, &offer.file, true)
    };
    assert!(!behind(&row, offer));
}

/// What the setup of a row that is behind would still fetch: the bytes of the steps not done,
/// read in the work folder the row names, and nothing for a step whose file and marker are there.
#[test]
fn an_upgrade_counts_the_bytes_of_the_steps_not_done_only() {
    let temp = TempDir::new("upgrade-bytes");
    let work = temp.join("m.prepared");
    let pack = work.join("pack").display().to_string();
    let before = strings(&["--pack", &pack, "--spec", "4"]);
    let offer = shipped_offer(SWIFT);
    let row = swift_row(SWIFT, &before);
    let fetch = offer
        .prepare
        .iter()
        .find_map(|step| step.download_bytes)
        .expect("the fetch states its bytes");
    let upgrade = upgrade_of(&row, offer).expect("behind");
    assert_eq!(
        (upgrade.key.as_str(), upgrade.download_bytes),
        (SWIFT, fetch)
    );

    std::fs::create_dir_all(work.join("mtp")).unwrap();
    std::fs::write(work.join("mtp/mtp-manifest.json"), b"{}").unwrap();
    std::fs::write(work.join("mtp/mtp-manifest.json.done"), b"done\n").unwrap();
    assert_eq!(upgrade_of(&row, offer).map(|up| up.download_bytes), Some(0));
    assert_eq!(upgrade_of(&swift_row("my-own", &before), offer), None);
}

/// An upgrade says whether it would add draft layers: Swift IQ3_S states `--mtp`, IQ3_XXS has none,
/// and a row of it that lacks another switch (the look-ahead moved into its profile) is offered the
/// setup for that alone.
#[test]
fn an_upgrade_says_whether_the_candidate_has_draft_layers() {
    let before = strings(&["--spec", "4"]);
    let swift = upgrade_of(&swift_row(SWIFT, &before), shipped_offer(SWIFT)).expect("behind");
    assert!(swift.draft_layers);

    const XXS: &str = "strata-swift-1-5-iq3-xxs";
    let offer = shipped_offer(XXS);
    let row = ModelSummary {
        backend: "strata".to_owned(),
        fields: serde_json::json!({ "args": ["--kv", "int8"] }),
        ..catalog_row(XXS, &offer.repo, &offer.file, true)
    };
    let xxs =
        upgrade_of(&row, offer).expect("behind: its look-ahead is not in the row's arguments");
    assert!(!xxs.draft_layers);
}
