//! A typed knob ranks where the raw option it replaces ranked (Task 32 review fix round): the
//! ceilings of vLLM and NInfer give the same launch lifted as raw, under a preset and a request or
//! without; a raw option written as an abbreviation the engine's parser accepts is read as the
//! option it abbreviates, and an ambiguous one is left as written, noted, and never lifted over;
//! a raw option after the typed one is counted and noted on every engine.

use super::llama_render::{plan_of, with_lift};
use super::typed_render::{FREETOKEN, NINFER, VLLM, count, last, launch, row};
use super::{request, strings};
use crate::backend_kind::knobs::Knob;
use crate::config::{Config, Profile};
use crate::launch::knobs::{
    KnobSource, PrecedenceNote, RowKeys, Sources, abbreviation_notes, read_source,
};
use crate::launch::lift::{KnobEdit, LiftError, LiftResult, lift};
use crate::testkit::TempDir;

/// The lift of one edit on the row `key`, with the row's `context` as the key of the ceiling.
fn lifted(
    config: &Config,
    key: &str,
    knob: Knob,
    field: &'static str,
    value: &str,
) -> Result<(Profile, LiftResult), LiftError> {
    let model = config.resolve_model(key).unwrap();
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob,
        field,
        value: value.into(),
    };
    lift(
        model.backend_kind().spec(),
        &model.args,
        &mut profile,
        &edit,
        &keys,
    )
    .map(|result| (profile, result))
}

/// The arguments of `key` under `preset` and the request's `extra`, before and after `edited`.
fn both(
    config: &Config,
    edited: &Config,
    key: &str,
    preset: &str,
    extra: &[&str],
) -> [Vec<String>; 2] {
    [config, edited].map(|config| launch(config, key, preset, extra).unwrap().args)
}

#[test]
fn vllm_a_ceiling_the_row_states_is_not_lifted_below_the_rank_of_the_preset() {
    // The row's `--max-model-len` outranks the preset's context option; the profile's figure
    // would rank as the row's `context` key, below it. The lift refuses rather than change which
    // ceiling the launch gets.
    let root = TempDir::new("typed-precedence-vllm-raw");
    let mut config = row(
        &root,
        VLLM,
        &["--max-model-len", "8192", "--max-num-seqs", "4"],
        None,
        4096,
    );
    config
        .presets
        .insert("tuned".to_owned(), strings(&["--ctx-size=16384"]));
    for preset in ["balanced", "tuned"] {
        let command = launch(&config, VLLM, preset, &[]).unwrap();
        assert_eq!(last(&command, "--max-model-len").as_deref(), Some("8192"));
    }
    let refused = lifted(&config, VLLM, Knob::Slots, "ceiling", "8192").unwrap_err();
    assert!(
        matches!(
            refused,
            LiftError::RawOutranksKey {
                field: "ceiling",
                option: "--max-model-len"
            }
        ),
        "{refused:?}"
    );
    // A neighbour lifts and leaves the ceiling where it is.
    let (profile, lift) = lifted(&config, VLLM, Knob::Slots, "count", "2").unwrap();
    assert_eq!(lift.args, strings(&["--max-model-len", "8192"]));
    let edited = with_lift(&config, VLLM, &profile, &lift);
    for preset in ["balanced", "tuned"] {
        let command = launch(&edited, VLLM, preset, &[]).unwrap();
        assert_eq!(last(&command, "--max-model-len").as_deref(), Some("8192"));
        assert_eq!(count(&command, "--max-model-len"), 1);
        assert_eq!(last(&command, "--max-num-seqs").as_deref(), Some("2"));
    }
}

#[test]
fn vllm_a_ceiling_the_context_key_holds_lifts_equal_with_and_without_a_preset() {
    let root = TempDir::new("typed-precedence-vllm-key");
    let mut config = row(&root, VLLM, &["--max-num-seqs", "4"], None, 4096);
    config
        .presets
        .insert("tuned".to_owned(), strings(&["--ctx-size=16384"]));
    let (profile, lift) = lifted(&config, VLLM, Knob::Slots, "ceiling", "4096").unwrap();
    assert_eq!(profile.context_per_slot, Some(4096));
    let edited = with_lift(&config, VLLM, &profile, &lift);
    for (preset, extra, ceiling) in [
        ("balanced", &[][..], "4096"),
        ("tuned", &[][..], "16384"),
        ("tuned", &["--max-model-len", "2048"][..], "2048"),
    ] {
        let [before, after] = both(&config, &edited, VLLM, preset, extra);
        assert_eq!(before, after, "{preset} {extra:?}");
        let command = launch(&edited, VLLM, preset, extra).unwrap();
        assert_eq!(last(&command, "--max-model-len").as_deref(), Some(ceiling));
    }
}

#[test]
fn ninfer_a_lifted_max_context_gives_the_same_ceiling_under_a_preset_and_a_request() {
    // Request, then preset, then the row's raw option, then the row's `context`: lifting the
    // row's option into the profile keeps its place below the preset and the request.
    let root = TempDir::new("typed-precedence-ninfer");
    let mut config = row(&root, NINFER, &["--max-context", "8192"], None, 4096);
    config
        .presets
        .insert("tuned".to_owned(), strings(&["--max-context", "16384"]));
    let (profile, lift) = lifted(&config, NINFER, Knob::Slots, "ceiling", "8192").unwrap();
    assert_eq!(profile.context_per_slot, Some(8192));
    assert!(lift.args.is_empty());
    let edited = with_lift(&config, NINFER, &profile, &lift);
    for (preset, extra, ceiling) in [
        ("balanced", &[][..], "8192"),
        ("tuned", &[][..], "16384"),
        ("tuned", &["--max-context=3072"][..], "3072"),
        ("balanced", &["--max-context", "2048"][..], "2048"),
    ] {
        let [before, after] = both(&config, &edited, NINFER, preset, extra);
        assert_eq!(before, after, "{preset} {extra:?}");
        let command = launch(&edited, NINFER, preset, extra).unwrap();
        assert_eq!(last(&command, "--max-context").as_deref(), Some(ceiling));
    }
}

#[test]
fn freetoken_an_abbreviated_option_is_read_and_replaced_as_the_option_it_abbreviates() {
    let root = TempDir::new("typed-precedence-ft-abbrev");
    let config = row(
        &root,
        FREETOKEN,
        &["--max-running", "8", "--max-prefill", "4096", "--seed", "1"],
        None,
        4096,
    );
    let plan = plan_of(&config, &request(FREETOKEN, "balanced", None, &[])).unwrap();
    let read = |field: &str| {
        plan.knobs()
            .readings
            .iter()
            .find(|reading| reading.field == field)
            .map(|reading| (reading.value.clone(), reading.source))
    };
    assert_eq!(read("count"), Some(("8".to_owned(), KnobSource::Raw)));
    assert_eq!(read("tokens"), Some(("4096".to_owned(), KnobSource::Raw)));
    assert!(plan.precedence().is_empty(), "{:?}", plan.precedence());

    let (profile, lift) = lifted(&config, FREETOKEN, Knob::Slots, "count", "2").unwrap();
    assert_eq!(profile.slots, Some(2));
    assert_eq!(
        lift.args,
        strings(&["--max-prefill", "4096", "--seed", "1"])
    );
    assert_eq!(lift.lifted, ["--max-running 8"]);
    let edited = with_lift(&config, FREETOKEN, &profile, &lift);
    let command = launch(&edited, FREETOKEN, "balanced", &[]).unwrap();
    assert_eq!(
        last(&command, "--max-running-requests").as_deref(),
        Some("2")
    );
    assert_eq!(count(&command, "--max-running-requests"), 1);
    assert_eq!(count(&command, "--max-running"), 0);
}

#[test]
fn freetoken_an_ambiguous_abbreviation_is_noted_left_as_written_and_never_lifted_over() {
    // `--max` starts four options of the engine. The adapter refuses it as well (it starts a
    // reserved one), so the rows are asked without a launch.
    let root = TempDir::new("typed-precedence-ft-ambiguous");
    let config = row(&root, FREETOKEN, &["--max", "8"], None, 4096);
    let model = config.resolve_model(FREETOKEN).unwrap();
    let spec = model.backend_kind().spec();
    assert!(
        read_source(spec, &model.args, KnobSource::Raw)
            .iter()
            .all(|reading| reading.field != "count"),
    );
    let sources = Sources {
        row_args: &model.args,
        ..Sources::default()
    };
    assert_eq!(
        abbreviation_notes(spec, &sources),
        [PrecedenceNote::AmbiguousAbbreviation {
            option: "--max".to_owned()
        }]
    );
    // The edit would be overridden by a token the engine refuses to read: it does not go in.
    let refused = lifted(&config, FREETOKEN, Knob::Slots, "count", "2").unwrap_err();
    assert!(
        matches!(refused, LiftError::AmbiguousAbbreviation { .. }),
        "{refused:?}"
    );
}

#[test]
fn vllm_an_abbreviated_option_is_read_and_an_ambiguous_one_is_noted() {
    let root = TempDir::new("typed-precedence-vllm-abbrev");
    let config = row(&root, VLLM, &["--max-num-s", "4"], None, 4096);
    let plan = plan_of(&config, &request(VLLM, "balanced", None, &[])).unwrap();
    let count_reading = plan
        .knobs()
        .readings
        .iter()
        .find(|reading| reading.field == "count")
        .map(|reading| reading.value.as_str());
    assert_eq!(count_reading, Some("4"));
    let (profile, lift) = lifted(&config, VLLM, Knob::Slots, "count", "2").unwrap();
    assert!(lift.args.is_empty());
    let edited = with_lift(&config, VLLM, &profile, &lift);
    let command = launch(&edited, VLLM, "balanced", &[]).unwrap();
    assert_eq!(last(&command, "--max-num-seqs").as_deref(), Some("2"));
    assert_eq!(count(&command, "--max-num-s"), 0);

    // `--max-num` is the start of `--max-num-seqs` and of `--max-num-batched-tokens`.
    let config = row(&root, VLLM, &["--max-num", "4"], None, 4096);
    let plan = plan_of(&config, &request(VLLM, "balanced", None, &[])).unwrap();
    assert!(
        plan.precedence()
            .contains(&PrecedenceNote::AmbiguousAbbreviation {
                option: "--max-num".to_owned()
            }),
        "{:?}",
        plan.precedence()
    );
    assert!(plan.knobs().readings.iter().all(|r| r.field != "count"));
    let refused = lifted(&config, VLLM, Knob::Slots, "count", "2").unwrap_err();
    assert!(
        matches!(refused, LiftError::AmbiguousAbbreviation { .. }),
        "{refused:?}"
    );
}

#[test]
fn ninfer_takes_no_abbreviation() {
    // NInfer's parser takes no abbreviation: `--max-conc` is not `--max-concurrency` there.
    let root = TempDir::new("typed-precedence-ninfer-exact");
    let config = row(&root, NINFER, &["--max-conc", "4"], None, 4096);
    let plan = plan_of(&config, &request(NINFER, "balanced", None, &[])).unwrap();
    assert!(plan.knobs().readings.iter().all(|r| r.field != "count"));
    assert!(plan.precedence().is_empty(), "{:?}", plan.precedence());
}

/// The three engines, the slot count they have an option for and the figure a raw option states.
const COUNTS: [(&str, &str); 3] = [
    (NINFER, "--max-concurrency"),
    (VLLM, "--max-num-seqs"),
    (FREETOKEN, "--max-running-requests"),
];

fn a_raw_option_after_the_typed_one(key: &str, option: &str) {
    let root = TempDir::new("typed-precedence-after");
    let profile = Profile {
        slots: Some(2),
        ..Profile::default()
    };
    let config = row(&root, key, &[option, "5"], Some(profile), 4096);
    let command = launch(&config, key, "balanced", &[]).unwrap();
    // Both are in the command, the typed one first; the engine takes the last.
    assert_eq!(count(&command, option), 2, "{key}");
    let values: Vec<&String> = command
        .args
        .iter()
        .enumerate()
        .filter(|(_, arg)| *arg == option)
        .filter_map(|(at, _)| command.args.get(at + 1))
        .collect();
    assert_eq!(values, ["2", "5"], "{key}");
    assert_eq!(last(&command, option).as_deref(), Some("5"), "{key}");
    let plan = plan_of(&config, &request(key, "balanced", None, &[])).unwrap();
    assert!(
        plan.precedence()
            .contains(&PrecedenceNote::RawOverridesTyped { knob: Knob::Slots }),
        "{key}: {:?}",
        plan.precedence()
    );
    assert_eq!(plan.printed_precedence().count(), 0, "{key}");
    let reading = plan
        .knobs()
        .readings
        .iter()
        .find(|reading| reading.field == "count")
        .unwrap();
    assert_eq!(
        (reading.value.as_str(), reading.source),
        ("5", KnobSource::Raw)
    );
}

#[test]
fn ninfer_a_raw_option_after_the_typed_one_counts_and_is_noted() {
    a_raw_option_after_the_typed_one(COUNTS[0].0, COUNTS[0].1);
}

#[test]
fn vllm_a_raw_option_after_the_typed_one_counts_and_is_noted() {
    a_raw_option_after_the_typed_one(COUNTS[1].0, COUNTS[1].1);
}

#[test]
fn freetoken_a_raw_option_after_the_typed_one_counts_and_is_noted() {
    a_raw_option_after_the_typed_one(COUNTS[2].0, COUNTS[2].1);
}

#[test]
fn a_raw_ceiling_next_to_the_typed_one_is_noted() {
    // The ceiling is written by the adapter, not by the profile, so the note comes from the
    // figures: the raw option wins on NInfer and on vLLM, and the plan says the profile lost.
    let root = TempDir::new("typed-precedence-ceiling");
    for (key, option) in [(NINFER, "--max-context"), (VLLM, "--max-model-len")] {
        let profile = Profile {
            context_per_slot: Some(8192),
            ..Profile::default()
        };
        let config = row(&root, key, &[option, "4096"], Some(profile), 8192);
        let command = launch(&config, key, "balanced", &[]).unwrap();
        assert_eq!(last(&command, option).as_deref(), Some("4096"), "{key}");
        let plan = plan_of(&config, &request(key, "balanced", None, &[])).unwrap();
        assert!(
            plan.precedence()
                .contains(&PrecedenceNote::RawOverridesTyped { knob: Knob::Slots }),
            "{key}: {:?}",
            plan.precedence()
        );
    }
    // And nothing to note when only one of them states the ceiling.
    let config = row(&root, NINFER, &["--max-context", "4096"], None, 4096);
    let plan = plan_of(&config, &request(NINFER, "balanced", None, &[])).unwrap();
    assert!(plan.precedence().is_empty(), "{:?}", plan.precedence());
}

#[test]
fn a_method_switched_off_leaves_the_depth_in_args_where_it_was() {
    // `off` has no word on the command line: the `--spec mtp` pair goes into the profile as the
    // method, and `--draft-tokens 3` is not turned into a depth that would then be unset.
    let root = TempDir::new("typed-precedence-spec-off");
    let config = row(
        &root,
        NINFER,
        &["--spec", "mtp", "--draft-tokens", "3"],
        None,
        4096,
    );
    let (profile, lift) = lifted(&config, NINFER, Knob::Speculative, "method", "off").unwrap();
    assert_eq!(lift.args, strings(&["--draft-tokens", "3"]));
    let speculative = profile.speculative.clone().unwrap();
    assert_eq!(speculative.depth, None);
    let edited = with_lift(&config, NINFER, &profile, &lift);
    let command = launch(&edited, NINFER, "balanced", &[]).unwrap();
    assert_eq!(count(&command, "--spec"), 0);
    assert_eq!(last(&command, "--draft-tokens").as_deref(), Some("3"));
}
