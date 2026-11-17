//! Which family a row is, what the slider may offer it, and how the launch's own rope words stand
//! to the offer. Synthetic tables and plans: nothing here reads a shipped file or a model.
//!
//! The owner's rule is what these tests hold: an extension exists only where a `yarn` record lists
//! the row's engine; a model in no family, or with a `native` record, ends at the length its file
//! states; the architecture string alone matches nothing.

use super::context_reach::table::ReachTable;
use super::context_reach::{
    Basis, Companion, RopeRow, companions_of, family_of, has_typed_rope, offer, stops_of,
};
use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::FitRule;
use crate::launch::LaunchCommand;
use crate::launch::plan::LaunchPlan;
use crate::model_file::gguf::GgufFacts;
use crate::testkit::plan_of;
use crate::units::Port;
use std::path::PathBuf;

/// Two families with one architecture string, as Swift 1.5 and Edge0 145B have, one of which
/// extends; a Qwen3-like family whose files state more than its makers train; a family with a
/// factor the makers state only as "up to 1,000,000"; a native one.
const TABLE: &str = r#"schema = 1

[[family]]
id = "flash"
label = "Flash Next"
trained_context = 262144
architecture = "qwen4exp"
repos = ["Qwen/Flash-Next", "ukisai/Swift-1.5-Flash-GGUF"]
names = ["Flash Next", "Swift Flash Next"]

[[family.reach]]
method = "yarn"
max_context = 1000000
original_context = 262144
engines = ["llama-cpp", "strata"]
basis = "maker"
source = "https://example.org/flash"
quote = "Context Length: 262,144 natively and extensible up to 1,000,000 tokens."
checked = "2026-11-17"

[[family.reach]]
method = "yarn"
max_context = 1048576
original_context = 262144
engines = ["strata"]
basis = "engine"
source = "https://example.org/engine"
quote = "A 1M-token run with yarn 4 was read end to end."
checked = "2026-11-17"

[[family]]
id = "edge"
label = "Edge"
trained_context = 262144
architecture = "qwen4exp"
repos = ["Edge0/Edge0-145B-q3k"]

[[family.reach]]
method = "native"
max_context = 262144
engines = ["edge0"]
basis = "maker"
source = "https://example.org/edge"
quote = "256K context."
checked = "2026-11-17"

[[family]]
id = "dense"
label = "Dense"
trained_context = 32768
header_context = 40960
architecture = "qwen3"
repos = ["Qwen/Dense-8B"]
names = ["Dense 8B"]

[[family.reach]]
method = "yarn"
max_context = 131072
original_context = 32768
engines = ["llama-cpp"]
basis = "maker"
source = "https://example.org/dense"
quote = "32,768 natively and 131,072 tokens with YaRN."
checked = "2026-11-17"

[[family]]
id = "short"
label = "Short"
trained_context = 32768
repos = ["Qwen/Short-1B"]

[[family.reach]]
method = "native"
max_context = 32768
engines = ["llama-cpp"]
basis = "maker"
source = "https://example.org/short"
quote = "Context Length: 32,768"
checked = "2026-11-17"
"#;

fn table() -> ReachTable {
    ReachTable::parse(TABLE).expect("the synthetic table follows its rules")
}

fn facts(context: u64, architecture: &str) -> GgufFacts {
    GgufFacts {
        context_length: Some(context),
        architecture: Some(architecture.to_owned()),
        ..GgufFacts::default()
    }
}

fn plan(kind: BackendKind, args: &[&str]) -> LaunchPlan {
    plan_of(&LaunchCommand {
        program: PathBuf::from("engine"),
        args: args.iter().map(ToString::to_string).collect(),
        env: Vec::new(),
        model_key: "m".to_owned(),
        port: Port::from(8081),
        backend: kind,
        backend_label: kind.as_str().to_owned(),
    })
}

fn flash() -> GgufFacts {
    facts(262_144, "qwen4exp")
}

fn id_of(facts: &GgufFacts, repo: Option<&str>) -> Option<String> {
    let table = table();
    family_of(&table, facts, repo).map(|family| family.id.clone())
}

// ---- matching ---------------------------------------------------------------------------------

#[test]
fn a_row_matches_by_its_repository_ignoring_case() {
    assert_eq!(
        id_of(&flash(), Some("Qwen/Flash-Next")).as_deref(),
        Some("flash")
    );
    assert_eq!(
        id_of(&flash(), Some("ukisai/swift-1.5-flash-gguf")).as_deref(),
        Some("flash"),
        "case never tells two repositories apart on the hub"
    );
    assert_eq!(id_of(&flash(), Some("someone/Else")), None);
    assert_eq!(
        id_of(&flash(), None),
        None,
        "no repository, no base model, no name"
    );
}

#[test]
fn a_fine_tune_matches_through_the_base_model_its_header_names() {
    for url in [
        "https://huggingface.co/Qwen/Flash-Next",
        "https://huggingface.co/Qwen/Flash-Next/",
        "https://huggingface.co/Qwen/Flash-Next/tree/main",
        "http://hf.co/qwen/flash-next",
        " https://www.huggingface.co/Qwen/Flash-Next ",
    ] {
        let mut file = flash();
        file.base_model_repos = vec![url.to_owned()];
        assert_eq!(
            id_of(&file, Some("someone/A-Fine-Tune")).as_deref(),
            Some("flash"),
            "{url}"
        );
    }
}

#[test]
fn an_address_that_is_not_the_hubs_names_no_base_model() {
    for url in [
        "https://github.com/Qwen/Flash-Next",
        "https://huggingface.co/Qwen",
        "Qwen/Flash-Next",
        "https://huggingface.co//Flash-Next",
    ] {
        let mut file = flash();
        file.base_model_repos = vec![url.to_owned()];
        assert_eq!(id_of(&file, None), None, "{url}");
    }
}

#[test]
fn a_row_matches_by_a_name_when_nothing_else_names_it() {
    let mut file = flash();
    file.name = Some("swift flash next".to_owned());
    assert_eq!(
        id_of(&file, None).as_deref(),
        Some("flash"),
        "general.name, case ignored"
    );
    let mut file = flash();
    file.base_model_names = vec!["Flash Next".to_owned()];
    assert_eq!(id_of(&file, None).as_deref(), Some("flash"));
    let mut part = flash();
    part.name = Some("Flash Next Coder".to_owned());
    assert_eq!(id_of(&part, None), None, "a name is compared whole");
}

#[test]
fn the_row_s_own_repository_outranks_the_base_model_it_was_made_from() {
    let mut file = flash();
    file.base_model_repos = vec!["https://huggingface.co/Qwen/Flash-Next".to_owned()];
    assert_eq!(
        id_of(&file, Some("Edge0/Edge0-145B-q3k")).as_deref(),
        Some("edge")
    );
}

#[test]
fn the_guards_hold_a_match_to_the_length_and_the_architecture_of_the_family() {
    // Another trained length, whatever the repository says.
    assert_eq!(
        id_of(&facts(131_072, "qwen4exp"), Some("Qwen/Flash-Next")),
        None
    );
    // Another architecture.
    assert_eq!(
        id_of(&facts(262_144, "llama"), Some("Qwen/Flash-Next")),
        None
    );
    // A file that states no architecture is held by its length alone; one that states no length
    // matches nothing.
    let mut bare = facts(262_144, "qwen4exp");
    bare.architecture = None;
    assert_eq!(
        id_of(&bare, Some("Qwen/Flash-Next")).as_deref(),
        Some("flash")
    );
    let mut unsized_ = flash();
    unsized_.context_length = None;
    assert_eq!(id_of(&unsized_, Some("Qwen/Flash-Next")), None);
}

#[test]
fn the_files_length_is_the_header_length_of_the_family_not_the_trained_one() {
    assert_eq!(
        id_of(&facts(40_960, "qwen3"), Some("Qwen/Dense-8B")).as_deref(),
        Some("dense")
    );
    assert_eq!(
        id_of(&facts(32_768, "qwen3"), Some("Qwen/Dense-8B")),
        None,
        "the files of this family state 40,960"
    );
}

#[test]
fn an_architecture_string_alone_matches_nothing() {
    assert_eq!(id_of(&flash(), None), None);
    let mut anonymous = flash();
    anonymous.name = Some("Nvfp4 Src".to_owned());
    assert_eq!(
        id_of(&anonymous, None),
        None,
        "the Edge0 skeleton names no base model"
    );
}

#[test]
fn swift_extends_and_edge0_does_not_though_their_files_carry_one_architecture() {
    let table = table();
    let llama = plan(BackendKind::LlamaCpp, &[]);
    let swift = offer(
        &table,
        &llama,
        &flash(),
        Some("ukisai/Swift-1.5-Flash-GGUF"),
        false,
    )
    .expect("the file states a length");
    assert!(swift.extension.is_some());
    let edge = offer(
        &table,
        &llama,
        &flash(),
        Some("Edge0/Edge0-145B-q3k"),
        false,
    )
    .expect("the file states a length");
    assert_eq!(edge.family.expect("a family").id, "edge");
    assert_eq!(edge.extension, None, "the family has a native record only");
}

// ---- the stops --------------------------------------------------------------------------------

fn stops(original: u64, max: u64) -> Vec<(u64, String)> {
    stops_by(original, max, Basis::Maker)
}

fn stops_by(original: u64, max: u64, basis: Basis) -> Vec<(u64, String)> {
    stops_of(original, max, basis)
        .into_iter()
        .map(|stop| (stop.tokens, stop.scale))
        .collect()
}

fn pair(tokens: u64, scale: &str) -> (u64, String) {
    (tokens, scale.to_owned())
}

#[test]
fn the_stops_are_the_original_times_two_and_four_up_to_the_maximum() {
    assert_eq!(stops(262_144, 524_288), [pair(524_288, "2")]);
    assert_eq!(
        stops(262_144, 1_048_576),
        [pair(524_288, "2"), pair(1_048_576, "4")]
    );
    assert_eq!(
        stops(32_768, 131_072),
        [pair(65_536, "2"), pair(131_072, "4")]
    );
    assert_eq!(
        stops(262_144, 2_097_152),
        [
            pair(524_288, "2"),
            pair(1_048_576, "4"),
            pair(2_097_152, "8")
        ]
    );
}

#[test]
fn a_round_figure_just_below_a_stop_is_that_stop() {
    for max in [1_000_000, 1_010_000, 1_048_000] {
        assert_eq!(
            stops(262_144, max),
            [pair(524_288, "2"), pair(1_048_576, "4")],
            "{max}: the makers' own factor is 4.0"
        );
    }
}

#[test]
fn a_maximum_that_is_no_stop_is_its_own_last_stop_with_the_scale_that_covers_it() {
    assert_eq!(stops(262_144, 400_000), [pair(400_000, "2")]);
    assert_eq!(
        stops(262_144, 900_000),
        [pair(524_288, "2"), pair(900_000, "4")],
        "far below 4 x the original: the scale is the power of two that covers it"
    );
    assert_eq!(
        stops(262_144, 1_000_000_000),
        [
            pair(524_288, "2"),
            pair(1_048_576, "4"),
            pair(2_097_152, "8"),
            pair(4_194_304, "16"),
            pair(8_388_608, "32"),
            pair(16_777_216, "64"),
            pair(33_554_432, "128"),
            pair(67_108_864, "256"),
            pair(134_217_728, "512"),
            pair(268_435_456, "1024"),
            pair(536_870_912, "2048"),
            pair(1_000_000_000, "4096"),
        ]
    );
}

#[test]
fn a_maximum_at_or_below_the_original_has_no_stops() {
    assert!(stops_of(262_144, 262_144, Basis::Maker).is_empty());
    assert!(stops_of(262_144, 1_000, Basis::Maker).is_empty());
}

// ---- how the launch's own rope words stand ------------------------------------------------------

fn row(kind: BackendKind, args: &[&str]) -> RopeRow {
    offer(
        &table(),
        &plan(kind, args),
        &flash(),
        Some("Qwen/Flash-Next"),
        false,
    )
    .expect("the file states a length")
    .row
}

#[test]
fn no_rope_word_is_none() {
    assert_eq!(row(BackendKind::LlamaCpp, &["-ngl", "99"]), RopeRow::None);
    assert_eq!(row(BackendKind::Strata, &["--kv", "int8"]), RopeRow::None);
}

#[test]
fn what_the_slider_writes_is_managed_whatever_the_stop() {
    for kind in [BackendKind::LlamaCpp, BackendKind::Strata] {
        for (scale, original) in [("2", Some("262144")), ("4", Some("262144")), ("4", None)] {
            let mut args = vec!["--rope-scaling", "yarn", "--rope-scale", scale];
            args.extend(
                original
                    .into_iter()
                    .flat_map(|value| ["--yarn-orig-ctx", value]),
            );
            assert_eq!(row(kind, &args), RopeRow::Managed, "{kind:?} {args:?}");
        }
    }
    assert_eq!(
        row(
            BackendKind::Strata,
            &[
                "--rope-scaling",
                "yarn",
                "--rope-scale",
                "2.0",
                "--yarn-orig-ctx",
                "262144"
            ]
        ),
        RopeRow::Managed,
        "2.0 is the scale of the stop that writes 2"
    );
}

#[test]
fn anything_else_the_launch_states_is_custom() {
    let custom: &[&[&str]] = &[
        &["--rope-scaling", "linear", "--rope-scale", "2"],
        &[
            "--rope-scaling",
            "yarn",
            "--rope-scale",
            "4",
            "--yarn-orig-ctx",
            "32768",
        ],
        &["--rope-scaling", "yarn", "--rope-scale", "3"],
        &["--rope-scaling", "yarn", "--rope-scale", "1"],
        &["--rope-scaling", "none"],
        &["--rope-scaling", "none", "--rope-scale", "4"],
        &["--rope-scale", "2"],
        &["--rope-scaling", "yarn"],
        &["--yarn-orig-ctx", "262144"],
        &["--rope-scaling", "yarn", "--rope-scale", "four"],
    ];
    for args in custom {
        assert_eq!(
            row(BackendKind::LlamaCpp, args),
            RopeRow::Custom,
            "{args:?}"
        );
    }
}

#[test]
fn a_custom_row_is_offered_nothing_and_a_row_of_no_family_is_custom_when_it_states_rope_words() {
    let table = table();
    let by_hand = plan(
        BackendKind::LlamaCpp,
        &[
            "--rope-scaling",
            "yarn",
            "--rope-scale",
            "4",
            "--yarn-orig-ctx",
            "32768",
        ],
    );
    let reach =
        offer(&table, &by_hand, &flash(), Some("Qwen/Flash-Next"), false).expect("a length");
    assert_eq!(reach.row, RopeRow::Custom);
    assert_eq!(reach.extension, None);
    assert_eq!(reach.family.expect("the family is still named").id, "flash");
    let stranger = offer(
        &table,
        &plan(
            BackendKind::LlamaCpp,
            &["--rope-scaling", "yarn", "--rope-scale", "2"],
        ),
        &flash(),
        None,
        false,
    )
    .expect("a length");
    assert_eq!(
        (stranger.row, stranger.family, stranger.extension),
        (RopeRow::Custom, None, None)
    );
}

// ---- the offer ---------------------------------------------------------------------------------

#[test]
fn a_listed_model_is_offered_its_stops_with_the_source_that_vouches() {
    let reach = offer(
        &table(),
        &plan(BackendKind::LlamaCpp, &["-ngl", "99"]),
        &flash(),
        Some("Qwen/Flash-Next"),
        false,
    )
    .expect("a length");
    assert_eq!(reach.trained_tokens, 262_144);
    assert_eq!(reach.row, RopeRow::None);
    let family = reach.family.expect("the family");
    assert_eq!(
        (family.id.as_str(), family.label.as_str()),
        ("flash", "Flash Next")
    );
    let extension = reach
        .extension
        .expect("llama.cpp is listed for this family");
    assert_eq!(extension.original_context, 262_144);
    assert_eq!(extension.max_tokens, 1_048_576);
    assert_eq!(
        extension
            .stops
            .iter()
            .map(|stop| (stop.tokens, stop.scale.as_str()))
            .collect::<Vec<_>>(),
        [(524_288, "2"), (1_048_576, "4")]
    );
    assert_eq!(extension.basis, Basis::Maker);
    assert_eq!(extension.source, "https://example.org/flash");
    assert_eq!(
        extension.companions,
        Vec::<Companion>::new(),
        "llama.cpp names no window"
    );
}

#[test]
fn of_two_records_with_the_same_stops_the_makers_speak_not_the_engine() {
    let reach = offer(
        &table(),
        &plan(BackendKind::Strata, &[]),
        &flash(),
        Some("Qwen/Flash-Next"),
        false,
    )
    .expect("a length");
    let extension = reach.extension.expect("Strata is listed");
    // The makers' 1,000,000 is the stop 1,048,576, the engine's own figure: the model card is cited.
    assert_eq!(extension.basis, Basis::Maker);
    assert_eq!(extension.source, "https://example.org/flash");
    assert_eq!(extension.max_tokens, 1_048_576);
}

#[test]
fn an_engine_no_record_lists_gets_no_extension_whatever_it_can_do() {
    // The record of `dense` lists llama.cpp only: Strata takes the same words and is offered nothing.
    let reach = offer(
        &table(),
        &plan(BackendKind::Strata, &[]),
        &facts(40_960, "qwen3"),
        Some("Qwen/Dense-8B"),
        false,
    )
    .expect("a length");
    assert_eq!(reach.family.expect("matched").id, "dense");
    assert_eq!(reach.extension, None);
}

#[test]
fn a_model_with_a_native_record_or_in_no_family_ends_at_its_files_length() {
    let table = table();
    let llama = plan(BackendKind::LlamaCpp, &[]);
    let short = offer(
        &table,
        &llama,
        &facts(32_768, "qwen3"),
        Some("Qwen/Short-1B"),
        false,
    )
    .expect("a length");
    assert_eq!(short.trained_tokens, 32_768);
    assert_eq!(short.family.expect("matched").id, "short");
    assert_eq!(short.extension, None);
    let stranger =
        offer(&table, &llama, &facts(32_768, "qwen3"), Some("a/b"), false).expect("a length");
    assert_eq!(
        (stranger.family, stranger.extension, stranger.row),
        (None, None, RopeRow::None)
    );
}

#[test]
fn a_file_that_states_no_length_has_no_reach() {
    let none = offer(
        &table(),
        &plan(BackendKind::LlamaCpp, &[]),
        &GgufFacts::default(),
        Some("Qwen/Flash-Next"),
        false,
    );
    assert_eq!(none, None);
}

#[test]
fn a_locked_rope_knob_takes_the_extension_away() {
    let reach = offer(
        &table(),
        &plan(BackendKind::LlamaCpp, &[]),
        &flash(),
        Some("Qwen/Flash-Next"),
        true,
    )
    .expect("a length");
    assert_eq!(reach.extension, None);
    assert_eq!(reach.family.expect("still matched").id, "flash");
}

#[test]
fn the_extension_starts_from_the_original_length_and_only_stops_past_the_files_length_are_kept() {
    // The files of `dense` state 40,960; the stops are from the 32,768 the makers train at.
    let reach = offer(
        &table(),
        &plan(BackendKind::LlamaCpp, &[]),
        &facts(40_960, "qwen3"),
        Some("Qwen/Dense-8B"),
        false,
    )
    .expect("a length");
    assert_eq!(reach.trained_tokens, 40_960);
    let extension = reach.extension.expect("offered");
    assert_eq!(extension.original_context, 32_768);
    assert_eq!(
        extension
            .stops
            .iter()
            .map(|stop| stop.tokens)
            .collect::<Vec<_>>(),
        [65_536, 131_072]
    );
    assert!(
        extension
            .stops
            .iter()
            .all(|stop| stop.tokens > reach.trained_tokens)
    );
}

#[test]
fn a_family_whose_first_stop_is_not_past_the_file_has_no_extension() {
    // The files claim more than the extension's first stop: nothing above them is offered.
    let table = ReachTable::parse(
        &TABLE
            .replace("header_context = 40960", "header_context = 90000")
            .replace("max_context = 131072", "max_context = 65000"),
    )
    .expect("a table");
    let reach = offer(
        &table,
        &plan(BackendKind::LlamaCpp, &[]),
        &facts(90_000, "qwen3"),
        Some("Qwen/Dense-8B"),
        false,
    )
    .expect("a length");
    assert_eq!(reach.extension, None);
}

// ---- companions and engines, over every kind ------------------------------------------------------

#[test]
fn strata_is_offered_the_window_unless_the_row_states_one() {
    let table = table();
    let ask = |args: &[&str]| {
        offer(
            &table,
            &plan(BackendKind::Strata, args),
            &flash(),
            Some("Qwen/Flash-Next"),
            false,
        )
        .and_then(|reach| reach.extension)
        .expect("offered")
        .companions
    };
    assert_eq!(
        ask(&[]),
        [Companion {
            field: "kv_resident",
            value: "32768".to_owned()
        }]
    );
    assert_eq!(ask(&["--kv-resident", "8192"]), Vec::<Companion>::new());
    assert_eq!(ask(&["--kv-resident=8192"]), Vec::<Companion>::new());
}

#[test]
fn an_extension_exists_only_for_an_engine_with_the_three_typed_rope_fields() {
    let table = table();
    for kind in BackendKind::ALL {
        let reach = offer(
            &table,
            &plan(kind, &[]),
            &flash(),
            Some("Qwen/Flash-Next"),
            false,
        )
        .expect("a length");
        let listed = matches!(kind, BackendKind::LlamaCpp | BackendKind::Strata);
        assert_eq!(
            has_typed_rope(kind),
            listed,
            "{kind:?}: today these two take the words"
        );
        assert_eq!(reach.extension.is_some(), listed, "{kind:?}");
    }
}

#[test]
fn a_companion_exists_only_for_an_engine_whose_fit_rule_names_a_window() {
    for kind in BackendKind::ALL {
        let names_a_window = matches!(
            kind.spec().caps.fit,
            FitRule::Pack(rule) if rule.kv_resident.is_some()
        );
        let companions = companions_of(&plan(kind, &[]));
        assert_eq!(!companions.is_empty(), names_a_window, "{kind:?}");
        assert!(
            companions
                .iter()
                .all(|companion| companion.field == "kv_resident"),
            "{kind:?}: the one companion there is"
        );
    }
}
