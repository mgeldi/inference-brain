//! The places of a prepared model and the text filled in with them. The candidate is invented: two
//! extra files, two steps, and a row.

use super::check;
use super::judge::launch_reserve;
use super::offer::Offer;
use super::prepared::{ExpandError, Places, Run, expand, places, row_fields, runs, unknown_word};
use super::synthetic::{PREPARED_TAIL, prepared_file};
use crate::launcher::fit::screen_reserve;
use std::path::{Path, PathBuf};

const DIGEST: &str = "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785";

fn offer() -> Offer {
    let tail = format!(
        r#"
[[candidate.extra]]
file = "draft.gguf"
size_bytes = 1000
sha256 = "{DIGEST}"

[[candidate.extra]]
file = "vocab.gguf"
size_bytes = 2000
sha256 = "{DIGEST}"

[[candidate.prepare]]
tool = "tools/split.py"
args = ["{{model}}", "{{work}}"]
makes = "{{work}}/split"

[[candidate.prepare]]
tool = "tools/pack.py"
args = ["--draft={{extra0}}", "{{extra1}}", "{{work}}/split"]
makes = "{{work}}/pack"

[candidate.floor]
ram_mib = 48000
memory_mib = 62000
"#
    );
    check::parse("p.toml", &prepared_file(&tail))
        .expect("valid")
        .remove(0)
}

fn here(offer: &Offer) -> Places {
    places(offer, &Path::new("models").join("org").join("m.gguf"))
}

#[test]
fn the_extra_files_of_a_model_in_a_folder_are_found_by_their_paths_from_the_repository() {
    let mut offer = offer();
    offer.file = "UD/m.gguf".to_owned();
    offer.extra[0].file = "UD/m-2.gguf".to_owned();
    let repo = Path::new("models").join("org");
    let places = places(&offer, &repo.join("UD").join("m.gguf"));
    let extra = repo.join("UD").join("m-2.gguf");
    assert_eq!(
        expand("{extra0}", &places),
        Ok(extra.to_str().expect("text").to_owned())
    );
}

#[test]
fn every_placeholder_is_replaced_by_its_place() {
    let offer = offer();
    let places = here(&offer);
    let folder = Path::new("models").join("org");
    let text = |path: PathBuf| path.to_str().expect("text").to_owned();
    assert_eq!(expand("{model}", &places), Ok(text(folder.join("m.gguf"))));
    assert_eq!(
        expand("{work}", &places),
        Ok(text(folder.join("m.prepared")))
    );
    assert_eq!(
        expand("a={extra0}", &places),
        Ok(format!("a={}", text(folder.join("draft.gguf"))))
    );
    assert_eq!(
        expand("{extra1}", &places),
        Ok(text(folder.join("vocab.gguf")))
    );
    assert_eq!(expand("no place", &places), Ok("no place".to_owned()));
    assert_eq!(places.work(), folder.join("m.prepared"));
}

#[test]
fn an_unknown_placeholder_is_an_error_and_is_never_passed_through() {
    let offer = offer();
    let places = here(&offer);
    for text in ["{nope}", "{extra2}", "{extra01}", "{extra}", "{model", "{}"] {
        assert!(
            matches!(expand(text, &places), Err(ExpandError::Unknown { .. })),
            "{text}"
        );
    }
}

#[test]
fn a_replacement_is_not_expanded_again() {
    let offer = offer();
    let places = places(&offer, Path::new("{extra0}.gguf"));
    assert_eq!(expand("{model}", &places), Ok("{extra0}.gguf".to_owned()));
}

#[test]
fn runs_fill_every_step_in_order() {
    let offer = offer();
    let places = here(&offer);
    let steps = runs(&offer, &places).expect("expands");
    let folder = Path::new("models").join("org");
    let text = |name: &str| folder.join(name).to_str().expect("text").to_owned();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].tool, "tools/split.py");
    assert_eq!(steps[0].args, [text("m.gguf"), text("m.prepared")]);
    assert_eq!(
        steps[0].makes,
        PathBuf::from(format!("{}/split", text("m.prepared")))
    );
    assert_eq!(steps[1].tool, "tools/pack.py");
    assert_eq!(
        steps[1].args,
        [
            format!("--draft={}", text("draft.gguf")),
            text("vocab.gguf"),
            format!("{}/split", text("m.prepared")),
        ]
    );
}

/// Strata's own steps (the pack, and the draft layers in three steps), the row naming both folders.
const DRAFT_LAYERS_TAIL: &str = r#"
[[candidate.prepare]]
tool = "tools/iq_pack.py"
args = ["--gguf", "{model}", "--out", "{work}/pack"]
makes = "{work}/pack/native_experts.txt"

[[candidate.prepare]]
tool = "tools/mtp_fetch.py"
args = ["fetch", "--out", "{work}/mtp"]
makes = "{work}/mtp/mtp-manifest.json"
optional = true

[[candidate.prepare]]
tool = "tools/mtp_rt.py"
args = ["--gguf", "{work}/mtp/mtp-q2_0.gguf", "--out", "{work}/mtp/rt"]
makes = "{work}/mtp/rt/dense.txt"
optional = true

[[candidate.prepare]]
tool = "tools/draft_vocab.py"
args = ["--gguf", "{model}", "--out", "{work}/mtp/rt/draft_vocab.bin"]
makes = "{work}/mtp/rt/draft_vocab.bin"
optional = true

[candidate.floor]
ram_mib = 48000
memory_mib = 62000
"#;

/// The files of a folder that the launch reads are made by the steps that write into it: each step
/// is done only with the members of its folder up to its own, and a step that makes no file of
/// such a folder (the fetch) states none.
#[test]
fn a_step_has_the_members_of_the_folder_the_row_names_up_to_its_own() {
    let text = prepared_file(DRAFT_LAYERS_TAIL).replace(
        "row_args = [\"--model\", \"{model}\"]",
        "row_args = [\"--pack\", \"{work}/pack\", \"--spec\", \"4\", \"--mtp\", \"{work}/mtp/rt\"]",
    );
    let offer = check::parse("p.toml", &text).expect("valid").remove(0);
    let steps = runs(&offer, &here(&offer)).expect("expands");
    let work = Path::new("models").join("org").join("m.prepared");
    let beside = |step: &Run| {
        (step.members.iter())
            .map(|file| file.strip_prefix(&work).expect("below the work folder"))
            .map(|file| file.to_str().expect("text").replace('\\', "/"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        beside(&steps[0]),
        [
            "pack/index.txt",
            "pack/dense.bin",
            "pack/native_experts.txt"
        ]
    );
    assert_eq!(beside(&steps[1]), [] as [&str; 0]);
    assert_eq!(
        beside(&steps[2]),
        ["mtp/rt/dense.txt", "mtp/rt/dense.bin", "mtp/rt/experts.bin"]
    );
    assert_eq!(
        beside(&steps[3]),
        [
            "mtp/rt/dense.txt",
            "mtp/rt/dense.bin",
            "mtp/rt/experts.bin",
            "mtp/rt/draft_vocab.bin"
        ]
    );
}

#[test]
fn every_row_the_setup_writes_reaches_the_floor_of_the_screen_reserve() {
    // A hand-written Pack row below this floor carries `reserve_short`; the setup's never does.
    let text = prepared_file(PREPARED_TAIL).replace(
        "row_args = [\"--model\", \"{model}\"]",
        "row_args = [\"--model\", \"{model}\", \"--vram-reserve-mib\", \"{reserve}\"]",
    );
    let offer = check::parse("p.toml", &text).expect("valid").remove(0);
    for card in [4_096, 12_288, 24_576, 32_607, 98_304] {
        let row = row_fields(&offer, &here(&offer), Some(card)).expect("expands");
        let stated: u64 = row.last().expect("the reserve").parse().expect("a number");
        assert!(
            stated >= screen_reserve::floor_mib(card),
            "{card} MiB: {stated}"
        );
    }
    assert_eq!(screen_reserve::floor_mib(32_607), 2_037);
    // the setup writes a twelfth of a 32 GB card: the floor left 1.4 to 1.75 GiB free (2026-11-14)
    let row = row_fields(&offer, &here(&offer), Some(32_607)).expect("expands");
    assert_eq!(row.last().map(String::as_str), Some("2717"));
}

#[test]
fn the_reserve_of_the_card_is_a_placeholder_of_the_row_only() {
    let offer = offer();
    let row = "row_args = [\"--model\", \"{model}\"]";
    let with_reserve = prepared_file(PREPARED_TAIL).replace(
        row,
        "row_args = [\"--model\", \"{model}\", \"--reserve\", \"{reserve}\"]",
    );
    let offer_with = check::parse("p.toml", &with_reserve)
        .expect("valid")
        .remove(0);
    let places = here(&offer_with);
    let model = expand("{model}", &places).expect("expands");
    assert_eq!(
        row_fields(&offer_with, &places, Some(24_576)),
        Ok(vec![
            "--model".to_owned(),
            model.clone(),
            "--reserve".to_owned(),
            launch_reserve(24_576).to_string(),
        ])
    );
    // Without a known card there is no reserve to put in, and a step has none ever.
    assert!(matches!(
        row_fields(&offer_with, &places, None),
        Err(ExpandError::Unknown { .. })
    ));
    assert_eq!(unknown_word("{reserve}", 0, "row_args"), None);
    assert_eq!(
        unknown_word("{reserve}", 0, "prepare.args"),
        Some("reserve".to_owned())
    );
    // The runtime's folder is a step's place only: a row never names it.
    assert_eq!(
        unknown_word("{runtime}/data/x.bin", 0, "prepare.args"),
        None
    );
    assert_eq!(
        unknown_word("{runtime}/data/x.bin", 0, "row_args"),
        Some("runtime".to_owned())
    );
    let runtime = std::path::Path::new("/runtime");
    let filled = here(&offer).with_runtime(runtime);
    assert_eq!(
        crate::product::pairs::prepared::expand("{runtime}/data/v.bin", &filled),
        Ok(format!("{}/data/v.bin", runtime.display()))
    );
    assert_eq!(
        row_fields(&offer, &here(&offer), None),
        Ok(vec!["--model".to_owned(), model])
    );
}
