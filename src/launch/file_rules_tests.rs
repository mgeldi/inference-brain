//! The rules that need a fact of the model file, judged over a resolved launch: R-02 (the block
//! of a K/V cache type must divide the attention head) and R-10 (MTP needs an MTP head in the
//! file). Both are warnings naming the numbers, never refusals, and a fact the file does not
//! state says nothing.
//!
//! The launch comes from the portable test catalog and states its cache types and its speculative
//! method as the **typed profile** of the row (which the engine spells `-ctk`, `-ctv` and
//! `draft-mtp`); some tests write them as raw arguments of the row instead. The facts come from a
//! `GgufFacts` the test writes.

use super::LaunchRequest;
use super::file_rules::{findings, wants};
use super::knobs::Finding;
use super::plan::{LaunchPlan, LaunchRole};
use crate::backends::builds::EngineBuilds;
use crate::config::schema_v2::{KvPair, KvPrecision, Speculative, SpeculativeMode};
use crate::config::{Config, ModelConfig, Profile, parse_config};
use crate::model_file::gguf::{GgufFacts, LayerCounts, Want};
use crate::testkit::{TempDir, isolate_cache_dirs};

const MODEL: &str = "llama-test";
const OFFENDING: u64 = 80;
const FITTING: u64 = 128;

/// The row of `MODEL` in `config`.
fn row(config: &mut Config) -> &mut ModelConfig {
    config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .expect("the fixture has the model")
}

/// The `Preview` plan of `MODEL`, whose typed profile states `kv` and `speculative` and whose raw
/// arguments are `args`. The row's v1 `kv` key is cleared: the engine reads the typed profile,
/// and the v1 key is the estimate's.
fn plan(
    temp: &TempDir,
    kv: Option<KvPair>,
    speculative: Option<Speculative>,
    args: &[&str],
) -> LaunchPlan {
    let mut config = parse_config(include_str!("../../tests/fixtures/catalog.toml"))
        .expect("the test catalog parses");
    isolate_cache_dirs(&mut config, temp);
    config.settings.model_dir = temp.join("models");
    let model = row(&mut config);
    model.kv = String::new();
    model.profile = Some(Profile {
        kv: kv.map(KvPrecision::Pair),
        speculative,
        ..Profile::default()
    });
    model.args = args.iter().map(ToString::to_string).collect();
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

/// A typed profile that asks for `mode`.
fn speculative(mode: SpeculativeMode) -> Option<Speculative> {
    Some(Speculative {
        mode: Some(mode),
        ..Speculative::default()
    })
}

/// A typed profile that asks for MTP with the draft model at `path`.
fn mtp_with_draft(path: &str) -> Option<Speculative> {
    Some(Speculative {
        mode: Some(SpeculativeMode::Mtp),
        model: Some(path.to_owned()),
        ..Speculative::default()
    })
}

/// The K and V cache types, as the profile states them.
fn kv(k: &str, v: &str) -> Option<KvPair> {
    Some(KvPair {
        k: Some(k.to_owned()),
        v: Some(v.to_owned()),
    })
}

/// A file with the head sizes a test states.
fn facts(key_length: Option<u64>, value_length: Option<u64>) -> GgufFacts {
    GgufFacts {
        key_length,
        value_length,
        ..GgufFacts::default()
    }
}

fn rules(found: &[Finding]) -> Vec<&'static str> {
    found.iter().map(|finding| finding.rule).collect()
}

#[test]
fn a_head_that_is_not_a_multiple_of_the_cache_block_warns_and_names_the_numbers() {
    let temp = TempDir::new("file-rules-head");
    let launch = plan(&temp, kv("q8_0", "f32"), None, &[]);

    let found = findings(&launch, &facts(Some(OFFENDING), Some(FITTING)));

    assert_eq!(rules(&found), vec!["R-02"], "{found:?}");
    assert_eq!(
        found[0].detail,
        "head size 80 is not a multiple of q8_0's block of 32"
    );
    assert_eq!(
        found[0].why,
        "the block of a quantised K/V cache type must divide the attention head size"
    );
}

#[test]
fn the_v_cache_type_is_judged_on_the_v_head_too() {
    let temp = TempDir::new("file-rules-v-head");
    let launch = plan(&temp, kv("f32", "q8_0"), None, &[]);

    let found = findings(&launch, &facts(Some(FITTING), Some(OFFENDING)));

    assert_eq!(rules(&found), vec!["R-02"], "{found:?}");
    assert_eq!(
        found[0].detail,
        "head size 80 is not a multiple of q8_0's block of 32"
    );
}

#[test]
fn a_cache_type_written_as_a_raw_argument_is_judged_too() {
    let temp = TempDir::new("file-rules-raw-argument");
    let launch = plan(&temp, None, None, &["-ctv", "iq4_nl"]);

    let found = findings(&launch, &facts(Some(FITTING), Some(OFFENDING)));

    assert_eq!(rules(&found), vec!["R-02"], "{found:?}");
    assert_eq!(
        found[0].detail,
        "head size 80 is not a multiple of iq4_nl's block of 32"
    );
}

#[test]
fn a_head_that_divides_a_block_states_nothing() {
    let temp = TempDir::new("file-rules-fits");

    let launch = plan(&temp, kv("q8_0", "q8_0"), None, &[]);
    assert!(rules(&findings(&launch, &facts(Some(FITTING), Some(FITTING)))).is_empty());

    // The one-element blocks: f32, f16 and bf16 divide every head.
    let launch = plan(&temp, kv("f16", "bf16"), None, &[]);
    assert!(rules(&findings(&launch, &facts(Some(OFFENDING), Some(OFFENDING)))).is_empty());

    // A profile that states no cache type states no block to divide by.
    let launch = plan(&temp, None, None, &[]);
    assert!(rules(&findings(&launch, &facts(Some(OFFENDING), Some(OFFENDING)))).is_empty());
}

#[test]
fn a_turbo_cache_type_pads_the_head_and_states_nothing() {
    let temp = TempDir::new("file-rules-turbo");
    let launch = plan(&temp, kv("turbo4", "turbo3"), None, &[]);

    let found = findings(&launch, &facts(Some(OFFENDING), Some(OFFENDING)));

    assert!(rules(&found).is_empty(), "{found:?}");
}

#[test]
fn a_head_the_file_does_not_state_states_nothing() {
    let temp = TempDir::new("file-rules-unknown-head");
    let launch = plan(&temp, kv("q8_0", "q8_0"), None, &[]);

    assert!(rules(&findings(&launch, &facts(None, None))).is_empty());
    // A cache type the block table does not know is as unknown as the head.
    let launch = plan(&temp, kv("zzz9", "zzz9"), None, &[]);
    assert!(
        rules(&findings(&launch, &facts(Some(OFFENDING), Some(OFFENDING)))).is_empty(),
        "an unknown cache type is no finding"
    );
}

#[test]
fn a_head_worked_out_from_the_embedding_and_the_head_count_is_divided() {
    let temp = TempDir::new("file-rules-head-from-embedding");
    let launch = plan(&temp, kv("q8_0", "q8_0"), None, &[]);

    // 320 over 4 heads is a head of 80: at fault against a block of 32.
    let at_fault = GgufFacts {
        embedding_length: Some(320),
        head_count: Some(LayerCounts::one(4)),
        ..GgufFacts::default()
    };
    assert_eq!(rules(&findings(&launch, &at_fault)), vec!["R-02"]);
    // 4096 over 32 heads is 128: a whole number of blocks.
    let fits = GgufFacts {
        embedding_length: Some(4_096),
        head_count: Some(LayerCounts::one(32)),
        ..GgufFacts::default()
    };
    assert!(rules(&findings(&launch, &fits)).is_empty());
    // An embedding and no head count states no head.
    let unknown = GgufFacts {
        embedding_length: Some(4_096),
        ..GgufFacts::default()
    };
    assert!(rules(&findings(&launch, &unknown)).is_empty());
}

#[test]
fn mtp_without_an_mtp_head_in_the_file_warns() {
    let temp = TempDir::new("file-rules-mtp");
    let launch = plan(&temp, None, speculative(SpeculativeMode::Mtp), &[]);
    let facts = GgufFacts {
        nextn_predict_layers: None,
        nextn_tensor: Some(false),
        ..GgufFacts::default()
    };

    let found = findings(&launch, &facts);

    assert_eq!(rules(&found), vec!["R-10"], "{found:?}");
    assert_eq!(
        found[0].detail,
        "the file states no `nextn_predict_layers` and its tensors hold no `blk.N.nextn.*` head"
    );
}

#[test]
fn mtp_with_the_head_announced_states_nothing() {
    let temp = TempDir::new("file-rules-mtp-present");
    let launch = plan(&temp, None, speculative(SpeculativeMode::Mtp), &[]);
    let announced = GgufFacts {
        nextn_predict_layers: Some(1),
        ..GgufFacts::default()
    };

    assert!(rules(&findings(&launch, &announced)).is_empty());
    // The tensor names are the second witness.
    let witnessed = GgufFacts {
        nextn_predict_layers: Some(0),
        nextn_tensor: Some(true),
        ..GgufFacts::default()
    };
    assert!(rules(&findings(&launch, &witnessed)).is_empty());
}

#[test]
fn a_fact_that_could_not_be_read_states_nothing() {
    let temp = TempDir::new("file-rules-mtp-unknown");
    let launch = plan(&temp, None, speculative(SpeculativeMode::Mtp), &[]);

    // A file the reader could not open: every fact is unknown.
    assert!(rules(&findings(&launch, &GgufFacts::default())).is_empty());
    // The key is absent and the tensor names were never read.
    let key_only = GgufFacts {
        nextn_predict_layers: None,
        nextn_tensor: None,
        ..GgufFacts::default()
    };
    assert!(rules(&findings(&launch, &key_only)).is_empty());
    // The names were read and hold no head, and the key states no head: that is a known absence.
    let read_names = GgufFacts {
        nextn_predict_layers: Some(0),
        nextn_tensor: Some(false),
        ..GgufFacts::default()
    };
    assert_eq!(rules(&findings(&launch, &read_names)), vec!["R-10"]);
}

#[test]
fn a_launch_without_mtp_states_nothing() {
    let temp = TempDir::new("file-rules-no-mtp");
    let facts = GgufFacts {
        nextn_predict_layers: None,
        nextn_tensor: Some(false),
        ..GgufFacts::default()
    };

    let launch = plan(&temp, None, speculative(SpeculativeMode::Ngram), &[]);
    assert!(rules(&findings(&launch, &facts)).is_empty());
    let launch = plan(&temp, None, speculative(SpeculativeMode::Draft), &[]);
    assert!(rules(&findings(&launch, &facts)).is_empty());
    let launch = plan(&temp, None, None, &["--spec-type", "ngram-mod"]);
    assert!(rules(&findings(&launch, &facts)).is_empty());
}

#[test]
fn the_finding_is_kept_on_the_plan_with_the_findings_of_its_arguments() {
    let temp = TempDir::new("file-rules-plan-channel");
    let mut launch = plan(&temp, kv("q8_0", "f32"), None, &[]);
    assert!(
        launch.knobs().findings.is_empty(),
        "the fixture's arguments break no rule of the engine"
    );

    let found = launch.record_file_rule_findings(&facts(Some(OFFENDING), Some(FITTING)));

    assert_eq!(rules(&found), vec!["R-02"]);
    assert_eq!(rules(&launch.knobs().findings), vec!["R-02"]);
    // Recording the same facts again adds no finding twice.
    launch.record_file_rule_findings(&facts(Some(OFFENDING), Some(FITTING)));
    assert_eq!(rules(&launch.knobs().findings), vec!["R-02"]);
}

/// A main file that holds no MTP head: the key is absent and the tensor names were read.
fn headless() -> GgufFacts {
    GgufFacts {
        nextn_predict_layers: None,
        nextn_tensor: Some(false),
        ..GgufFacts::default()
    }
}

#[test]
fn mtp_with_a_draft_file_of_its_own_states_nothing() {
    // The head of such a launch is loaded from the draft file (a separate head file beside a main
    // file that holds none), so the main file's missing head is no finding.
    let temp = TempDir::new("file-rules-mtp-draft");
    // Every spelling of a draft the engine's rule lists: `draft_model`'s three (one of them the
    // `_` and `=` form), and the four that name a Hugging Face repository.
    let spellings: [&[&str]; 9] = [
        &["-md", "/models/mtp-head.gguf"],
        &["--model-draft", "/models/mtp-head.gguf"],
        &["--spec-draft-model", "/models/mtp-head.gguf"],
        &["--spec_draft_model=/models/mtp-head.gguf"],
        &["--spec-draft-hf", "example/mtp-head"],
        &["--spec-draft-hf=example/mtp-head"],
        &["-hfd", "example/mtp-head:Q8_0"],
        &["-hfrd", "example/mtp-head:Q8_0"],
        &["--hf-repo-draft", "example/mtp-head"],
    ];
    for args in spellings {
        let mut raw = vec!["--spec-type", "draft-mtp"];
        raw.extend_from_slice(args);
        let launch = plan(&temp, None, None, &raw);
        let found = findings(&launch, &headless());
        assert!(rules(&found).is_empty(), "{args:?}: {found:?}");
    }
    // The typed profile's draft model is the same launch.
    let launch = plan(&temp, None, mtp_with_draft("/models/mtp-head.gguf"), &[]);
    let found = findings(&launch, &headless());
    assert!(rules(&found).is_empty(), "typed draft model: {found:?}");
    // Without a draft file the same main file is at fault.
    let launch = plan(&temp, None, speculative(SpeculativeMode::Mtp), &[]);
    assert_eq!(rules(&findings(&launch, &headless())), vec!["R-10"]);
}

#[test]
fn mtp_is_found_in_every_spelling_of_the_speculative_type() {
    // `--spec-type` takes a comma list, and it may repeat (every occurrence adds its types).
    let temp = TempDir::new("file-rules-mtp-spellings");
    let asking: [&[&str]; 6] = [
        &["--spec-type", "draft-mtp,ngram-mod"],
        &["--spec-type", "ngram-mod,draft-mtp"],
        &["--spec-type", "draft-mtp", "--spec-type", "ngram-mod"],
        &["--spec-type", "ngram-mod", "--spec-type", "draft-mtp"],
        &["--spec_type=ngram-mod,draft-mtp,draft-simple"],
        &[
            "--spec-type",
            "ngram-mod",
            "--spec-type=draft-simple,draft-mtp",
        ],
    ];
    for args in asking {
        let launch = plan(&temp, None, None, args);
        let found = findings(&launch, &headless());
        assert_eq!(rules(&found), vec!["R-10"], "{args:?}: {found:?}");
    }
    // The typed profile asks for MTP and the row adds another type by hand.
    let launch = plan(
        &temp,
        None,
        speculative(SpeculativeMode::Mtp),
        &["--spec-type", "ngram-mod"],
    );
    assert_eq!(rules(&findings(&launch, &headless())), vec!["R-10"]);
    // Types that are not MTP, in any list, ask for no head.
    let quiet: [&[&str]; 8] = [
        &["--spec-type", "ngram-mod,draft-simple"],
        &["--spec-type", "ngram-mod", "--spec-type", "draft-simple"],
        &["--spec-type", "draft-mtpx,xdraft-mtp"],
        // A list naming `none` is no speculation for the engine, whatever else it names: its
        // parse of `--spec-type` answers the empty set, so nothing is asked of the file.
        &["--spec-type", "draft-mtp,none"],
        &["--spec-type", "none,draft-mtp"],
        &["--spec-type", " ngram-mod , draft-mtp , none "],
        &["--spec-type", "draft-mtp", "--spec-type", "none"],
        &["--spec_type=ngram-mod,draft-mtp", "--spec-type", "none"],
    ];
    for args in quiet {
        let launch = plan(&temp, None, None, args);
        let found = findings(&launch, &headless());
        assert!(rules(&found).is_empty(), "{args:?}: {found:?}");
    }
    // The typed profile's `off` spells `none` to the engine: with a raw list that names MTP the
    // launch states both, and the one that says no speculation is what the engine runs.
    let launch = plan(
        &temp,
        None,
        speculative(SpeculativeMode::Off),
        &["--spec-type", "draft-mtp"],
    );
    let found = findings(&launch, &headless());
    assert!(
        rules(&found).is_empty(),
        "typed off with a raw list: {found:?}"
    );
}

/// A file whose heads are worked out from its embedding and the per-layer head counts `counts`.
fn per_layer(embedding: u64, counts: Vec<u64>) -> GgufFacts {
    GgufFacts {
        embedding_length: Some(embedding),
        head_count: Some(LayerCounts::per_layer(counts)),
        ..GgufFacts::default()
    }
}

#[test]
fn a_per_layer_head_count_works_out_a_head_only_when_the_layers_agree() {
    let temp = TempDir::new("file-rules-per-layer");
    let launch = plan(&temp, kv("q8_0", "q8_0"), None, &[]);

    // Every layer that attends has 4 heads: 320 over 4 is a head of 80.
    let agree = per_layer(320, vec![0, 4, 0, 4]);
    assert_eq!(rules(&findings(&launch, &agree)), vec!["R-02"]);
    // 4096 over 32 heads is 128, a whole number of blocks.
    let fits = per_layer(4_096, vec![0, 32, 0, 32]);
    assert!(rules(&findings(&launch, &fits)).is_empty());
    // The layers disagree (4 heads and 8): there is no single head to divide.
    let disagree = per_layer(320, vec![0, 4, 0, 8]);
    assert!(rules(&findings(&launch, &disagree)).is_empty());
    // No layer attends: the head count states no head.
    let none = per_layer(320, vec![0, 0]);
    assert!(rules(&findings(&launch, &none)).is_empty());
}

#[test]
fn each_side_of_the_cache_falls_back_to_the_embedding_and_never_to_the_other_side() {
    // llama.cpp sizes each side's head as `n_embd / n_head` and lets the file's key length (value
    // length) override its own side only. 4096 over 32 heads is 128, and the file states a value
    // length of 80 and no key length: the K head is 128, the V head 80.
    let temp = TempDir::new("file-rules-sides");
    let facts = GgufFacts {
        value_length: Some(OFFENDING),
        embedding_length: Some(4_096),
        head_count: Some(LayerCounts::one(32)),
        ..GgufFacts::default()
    };

    let both = plan(&temp, kv("q8_0", "q8_0"), None, &[]);
    let found = findings(&both, &facts);
    assert_eq!(rules(&found), vec!["R-02"], "{found:?}");
    assert_eq!(
        found[0].detail,
        "head size 80 is not a multiple of q8_0's block of 32"
    );
    let k_only = plan(&temp, kv("q8_0", "f16"), None, &[]);
    assert!(
        rules(&findings(&k_only, &facts)).is_empty(),
        "the K head is 128, not the value length"
    );

    // A value length alone gives the K cache no head: nothing to divide.
    let only_value = GgufFacts {
        value_length: Some(OFFENDING),
        ..GgufFacts::default()
    };
    assert!(rules(&findings(&k_only, &only_value)).is_empty());
}

#[test]
fn a_turbo_head_is_padded_to_a_multiple_of_its_block_before_it_is_divided() {
    // The turbo types hold 128 values per block and the engine pads the head up to a multiple of
    // 128, so no head is ever at fault: 80 pads to 128, 200 to 256. The same heads against a
    // 32-value type show what the padding saves: 80 fits it and 200 does not.
    let temp = TempDir::new("file-rules-turbo-padding");
    for turbo in ["turbo2", "turbo3", "turbo4"] {
        let launch = plan(&temp, kv(turbo, turbo), None, &[]);
        for head in [OFFENDING, 200, 384] {
            let found = findings(&launch, &facts(Some(head), Some(head)));
            assert!(rules(&found).is_empty(), "{turbo}, head {head}: {found:?}");
        }
    }
    let launch = plan(&temp, kv("q8_0", "q8_0"), None, &[]);
    assert_eq!(
        rules(&findings(&launch, &facts(Some(200), Some(200)))).len(),
        1
    );
}

#[test]
fn the_file_is_read_only_as_far_as_a_rule_could_look() {
    let temp = TempDir::new("file-rules-wants");
    let draft = ["-md", "/models/mtp-head.gguf"];

    // Nothing a rule reads: no file to read.
    assert_eq!(wants(&plan(&temp, None, None, &[])), None);
    assert_eq!(
        wants(&plan(&temp, None, speculative(SpeculativeMode::Ngram), &[])),
        None
    );
    // MTP in a list that names `none`: the engine speculates with nothing, so no rule looks.
    assert_eq!(
        wants(&plan(&temp, None, None, &["--spec-type", "draft-mtp,none"])),
        None
    );
    // A cache type: the metadata, which holds the head.
    assert_eq!(
        wants(&plan(&temp, kv("q8_0", "q8_0"), None, &[])),
        Some(Want::Metadata)
    );
    assert_eq!(
        wants(&plan(&temp, None, None, &["-ctv", "q4_0"])),
        Some(Want::Metadata)
    );
    // MTP from the main file: the tensor names too, whether the head is announced there.
    assert_eq!(
        wants(&plan(&temp, None, speculative(SpeculativeMode::Mtp), &[])),
        Some(Want::TensorNames)
    );
    assert_eq!(
        wants(&plan(
            &temp,
            kv("q8_0", "q8_0"),
            speculative(SpeculativeMode::Mtp),
            &[]
        )),
        Some(Want::TensorNames)
    );
    // MTP with a draft file: the head is not in the main file, and nothing else is asked.
    assert_eq!(
        wants(&plan(
            &temp,
            None,
            speculative(SpeculativeMode::Mtp),
            &draft
        )),
        None
    );
}
