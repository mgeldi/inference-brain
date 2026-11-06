//! `LaunchPlan::judge_model_file`: the real launch plan of a row, resolved from the catalog,
//! reads the GGUF artifact it names (as far as the file rules could look) and carries the
//! findings of R-02 and R-10 afterwards. Resolving the plan alone reads no file and carries none.
//! The catalog is the portable test catalog; the artifacts are synthetic GGUF documents.

use super::file_facts::{planned_read, reads};
use crate::backends::builds::EngineBuilds;
use crate::config::parse_config;
use crate::launch::LaunchRequest;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::model_file::gguf::Want;
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, isolate_cache_dirs};

const MODEL: &str = "llama-test";

/// A main file: the head sizes, and no MTP head anywhere.
fn main_file(head: u64) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "qwen35")
        .number("qwen35.attention.key_length", head)
        .number("qwen35.attention.value_length", head)
        .tensor("blk.0.attn_q.weight", &[8, 8], 10, 0)
        .bytes()
}

/// The `Preview` plan of `MODEL` with the artifact `weights` under the name `file` and the raw
/// arguments `args`.
fn plan_of(temp: &TempDir, file: &str, weights: &[u8], args: &[&str]) -> LaunchPlan {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml"))
        .expect("the test catalog parses");
    isolate_cache_dirs(&mut config, temp);
    config.settings.model_dir = temp.join("models");
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .expect("the fixture has the model");
    model.file = file.to_owned();
    model.args = args.iter().map(ToString::to_string).collect();
    temp.write(std::path::Path::new("models").join(file), weights);
    let request = LaunchRequest {
        model: MODEL.to_owned(),
        preset: config.settings.default_preset.clone(),
        port: Some(config.settings.default_port),
        extra_args: Vec::new(),
    };
    LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .expect("the fixture launches")
}

fn rules(plan: &LaunchPlan) -> Vec<&'static str> {
    plan.knobs()
        .findings
        .iter()
        .map(|finding| finding.rule)
        .collect()
}

#[test]
fn a_resolved_plan_alone_reads_no_file_and_carries_no_file_rule_finding() {
    // The file offends its cache type, and resolving a plan (which the daemon does under its
    // lock) knows nothing of it.
    let temp = TempDir::new("file-facts-resolve");
    let plan = plan_of(&temp, "test.gguf", &main_file(80), &["-ctk", "q8_0"]);

    assert_eq!(rules(&plan), Vec::<&str>::new());
    // Resolving is not judging: the read the rules plan for this launch is not performed.
    assert_eq!(planned_read(&plan).map(|read| read.1), Some(Want::Metadata));
    assert!(reads().is_empty(), "resolving a plan read a file");
}

#[test]
fn judging_the_model_file_puts_the_findings_on_the_launch_plan_and_hands_them_back() {
    let temp = TempDir::new("file-facts-judge");
    let mut plan = plan_of(&temp, "test.gguf", &main_file(80), &["-ctk", "q8_0"]);
    // The rule that can fire on this launch reads the metadata of the artifact the row names, and
    // stops there.
    assert_eq!(
        planned_read(&plan),
        Some((temp.join("models/test.gguf"), Want::Metadata))
    );

    let found = plan.judge_model_file();

    // The read it performed: the artifact the row names, and no further than its metadata.
    assert_eq!(
        reads(),
        vec![(temp.join("models/test.gguf"), Want::Metadata)]
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].to_string(),
        "R-02: head size 80 is not a multiple of q8_0's block of 32"
    );
    assert_eq!(rules(&plan), vec!["R-02"]);
    // Judging again finds it again and keeps it on the plan once.
    assert_eq!(plan.judge_model_file().len(), 1);
    assert_eq!(
        reads(),
        vec![(temp.join("models/test.gguf"), Want::Metadata)]
    );
    assert_eq!(rules(&plan), vec!["R-02"]);
}

#[test]
fn an_mtp_launch_of_a_main_file_without_the_head_is_judged_from_its_tensor_names() {
    let temp = TempDir::new("file-facts-mtp");
    let mut plan = plan_of(
        &temp,
        "test.gguf",
        &main_file(128),
        &["--spec-type", "ngram-mod,draft-mtp"],
    );
    // R-10 is the rule that can fire here, and it is the one that looks past the metadata.
    assert_eq!(
        planned_read(&plan).map(|read| read.1),
        Some(Want::TensorNames)
    );

    let found = plan.judge_model_file();

    // One read, and it went past the metadata to the names: that is where R-10's witness is.
    assert_eq!(
        reads(),
        vec![(temp.join("models/test.gguf"), Want::TensorNames)]
    );
    assert_eq!(rules(&plan), vec!["R-10"], "{found:?}");
}

#[test]
fn an_mtp_launch_with_a_head_file_of_its_own_states_nothing() {
    // The main file holds no head and the launch names the file that does: it works, and the
    // plan carries no finding.
    let temp = TempDir::new("file-facts-head-file");
    let head = temp.write(
        "models/mtp-head.gguf",
        Gguf::new().number("qwen35.nextn_predict_layers", 4).bytes(),
    );
    let head = head.display().to_string();
    let mut plan = plan_of(
        &temp,
        "test.gguf",
        &main_file(128),
        &["--spec-type", "draft-mtp", "-md", &head],
    );

    // The draft file is the head's home, so the main file is asked nothing: no read is planned.
    assert_eq!(planned_read(&plan).map(|read| read.1), None);
    assert!(plan.judge_model_file().is_empty());
    assert!(
        reads().is_empty(),
        "the judge read a main file whose MTP head comes from a file of its own"
    );
    assert_eq!(rules(&plan), Vec::<&str>::new());
}

#[test]
fn the_artifact_read_is_the_one_the_launch_names() {
    // The row's weights fit; the row's own arguments name another file, the last `-m`, which
    // does not.
    let temp = TempDir::new("file-facts-names");
    let other = temp.write("models/other.gguf", main_file(80));
    let other = other.display().to_string();
    let mut plan = plan_of(
        &temp,
        "test.gguf",
        &main_file(128),
        &["-ctk", "q8_0", "-m", &other],
    );

    assert_eq!(plan.judge_model_file().len(), 1);
    // The file the judge opened is the one the launch's arguments name, not the row's own.
    assert_eq!(
        reads(),
        vec![(std::path::PathBuf::from(&other), Want::Metadata)]
    );
}

#[test]
fn what_cannot_be_read_states_nothing() {
    let temp = TempDir::new("file-facts-unreadable");
    let args = ["-ctk", "q8_0"];

    // Not a GGUF: the read is planned and happens, and its facts are unknown.
    let mut plan = plan_of(&temp, "test.gguf", b"weights", &args);
    assert!(plan.judge_model_file().is_empty());
    assert_eq!(
        reads(),
        vec![(temp.join("models/test.gguf"), Want::Metadata)]
    );
    // Not named like one, though its bytes would offend: no read is planned, and none happens.
    let mut plan = plan_of(&temp, "test.bin", &main_file(80), &args);
    assert_eq!(
        planned_read(&plan),
        None,
        "an artifact not named like a GGUF is not opened"
    );
    assert!(plan.judge_model_file().is_empty());
    assert!(
        reads().is_empty(),
        "the judge opened a file whose name it does not read"
    );
    // Gone.
    let mut plan = plan_of(&temp, "test.gguf", &main_file(80), &args);
    std::fs::remove_file(temp.join("models/test.gguf")).expect("take the artifact away");
    // The rules could fire, and plan no read: the artifact is not there.
    assert_eq!(
        planned_read(&plan).map(|read| read.1),
        None,
        "an artifact that is not there is not read"
    );
    assert!(plan.judge_model_file().is_empty());
    assert!(
        reads().is_empty(),
        "the judge opened an artifact that is not there"
    );
}

#[test]
fn a_launch_no_rule_can_fire_on_judges_nothing() {
    let temp = TempDir::new("file-facts-quiet");
    let mut plan = plan_of(&temp, "test.gguf", &main_file(80), &[]);

    // The same artifact the test above judges is here: a read of it would find a head of 80, and
    // with no cache type stated and no MTP asked for, no rule can say anything about it. So the
    // finding is not the proof; the read the rules plan is, and they plan none.
    assert_eq!(
        planned_read(&plan),
        None,
        "a launch no rule can fire on reads no file"
    );
    assert!(plan.judge_model_file().is_empty());
    assert!(
        reads().is_empty(),
        "the judge read the file of a launch no rule can fire on"
    );
    assert_eq!(rules(&plan), Vec::<&str>::new());
}
