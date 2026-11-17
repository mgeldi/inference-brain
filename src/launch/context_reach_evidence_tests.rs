//! Whose word the offer is, and what it may claim: the record that speaks when several list the
//! engine (the makers' before a recorded run before the engine's, the furthest first), the
//! maximum the makers alone round, the factor a source states or does not, the family a header
//! that scales on its own is no member of, and the sentence's reason when an engine has no offer.
//! Synthetic tables and files: nothing here reads the shipped table or a model.

use super::context_reach::table::ReachTable;
use super::context_reach::{Basis, RopeRow, offer, stops_of};
use crate::backend_kind::BackendKind;
use crate::launch::LaunchCommand;
use crate::launch::plan::LaunchPlan;
use crate::model_file::gguf::GgufFacts;
use crate::testkit::plan_of;
use crate::units::Port;
use std::path::PathBuf;

/// One family of 262,144 with the records `records`, each a `[[family.reach]]` table.
fn table_of(records: &[&str]) -> ReachTable {
    let mut text = String::from(
        r#"schema = 1

[[family]]
id = "flash"
label = "Flash Next"
trained_context = 262144
architecture = "qwen4exp"
repos = ["Qwen/Flash-Next"]
"#,
    );
    for record in records {
        text.push_str("\n[[family.reach]]\nmethod = \"yarn\"\noriginal_context = 262144\n");
        text.push_str(record);
        text.push('\n');
    }
    ReachTable::parse(&text).unwrap_or_else(|error| panic!("{error}"))
}

fn record(basis: &str, max: u64, engines: &str) -> String {
    let source = if basis == "measured" {
        "docs/development/long-context.md"
    } else {
        "https://example.org/source"
    };
    format!(
        "max_context = {max}\nengines = [{engines}]\nbasis = \"{basis}\"\nsource = \"{source}/{basis}\"\n\
         quote = \"A sentence.\"\nchecked = \"2026-11-17\""
    )
}

fn plan(kind: BackendKind) -> LaunchPlan {
    plan_of(&LaunchCommand {
        program: PathBuf::from("engine"),
        args: Vec::new(),
        env: Vec::new(),
        model_key: "m".to_owned(),
        port: Port::from(8081),
        backend: kind,
        backend_label: kind.as_str().to_owned(),
    })
}

fn facts() -> GgufFacts {
    GgufFacts {
        context_length: Some(262_144),
        architecture: Some("qwen4exp".to_owned()),
        ..GgufFacts::default()
    }
}

/// The basis, the source and the last stop of what `table` offers a Flash row on Strata.
fn speaks(table: &ReachTable) -> (Basis, String, u64) {
    let extension = offer(
        table,
        &plan(BackendKind::Strata),
        &facts(),
        Some("Qwen/Flash-Next"),
        false,
    )
    .and_then(|reach| reach.extension)
    .expect("an extension is offered");
    (extension.basis, extension.source, extension.max_tokens)
}

const STRATA: &str = r#""strata""#;

#[test]
fn of_records_that_reach_equally_far_the_makers_speak_before_a_run_before_the_engine() {
    // The makers' 1,000,000 is the stop 1,048,576, which is what the engine's and the run's
    // 1,048,576 are: three equals, whatever the order of the file.
    let engine = record("engine", 1_048_576, STRATA);
    let measured = record("measured", 1_048_576, STRATA);
    let maker = record("maker", 1_000_000, STRATA);
    for order in [
        [&engine, &measured, &maker],
        [&maker, &measured, &engine],
        [&measured, &engine, &maker],
    ] {
        let (basis, source, last) = speaks(&table_of(&order.map(String::as_str)));
        assert_eq!((basis, last), (Basis::Maker, 1_048_576));
        assert_eq!(source, "https://example.org/source/maker");
    }
    let (basis, source, _) = speaks(&table_of(&[engine.as_str(), measured.as_str()]));
    assert_eq!(basis, Basis::Measured);
    assert_eq!(source, "docs/development/long-context.md/measured");
    let (basis, _, _) = speaks(&table_of(&[engine.as_str()]));
    assert_eq!(basis, Basis::Engine);
}

#[test]
fn of_equals_in_basis_too_the_first_of_the_file_speaks() {
    let first = record("maker", 1_048_576, STRATA).replace("source/maker", "first");
    let second = record("maker", 1_048_576, STRATA).replace("source/maker", "second");
    let (_, source, _) = speaks(&table_of(&[first.as_str(), second.as_str()]));
    assert_eq!(source, "https://example.org/first");
}

#[test]
fn a_record_that_reaches_further_speaks_before_a_stronger_basis() {
    let engine = record("engine", 2_097_152, STRATA);
    let maker = record("maker", 1_000_000, STRATA);
    let (basis, _, last) = speaks(&table_of(&[maker.as_str(), engine.as_str()]));
    assert_eq!((basis, last), (Basis::Engine, 2_097_152));
}

#[test]
fn only_the_makers_round_a_figure_to_the_stop_above_it() {
    let pair = |tokens: u64, scale: &str| (tokens, scale.to_owned());
    let stops = |basis| {
        stops_of(262_144, 1_000_000, basis)
            .into_iter()
            .map(|stop| (stop.tokens, stop.scale))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        stops(Basis::Maker),
        [pair(524_288, "2"), pair(1_048_576, "4")]
    );
    for basis in [Basis::Engine, Basis::Measured] {
        assert_eq!(
            stops(basis),
            [pair(524_288, "2"), pair(1_000_000, "4")],
            "{basis:?}: a run to 1,000,000 is not offered as 1,048,576"
        );
    }
    // Through the offer: an engine's document that says 1,000,000 ends the slider there.
    let (_, _, last) = speaks(&table_of(&[record("engine", 1_000_000, STRATA).as_str()]));
    assert_eq!(last, 1_000_000);
    let (_, _, last) = speaks(&table_of(&[record("maker", 1_000_000, STRATA).as_str()]));
    assert_eq!(last, 1_048_576);
}

#[test]
fn no_stop_has_a_factor_past_the_one_the_largest_figure_needs() {
    // 1,000,000 needs a factor of 4: the largest stop writes 4 and no table can make it 8, since a
    // figure just above 4 x the original is refused (`context_reach_table_tests`).
    for basis in [Basis::Maker, Basis::Engine, Basis::Measured] {
        let stops = stops_of(262_144, 1_000_000, basis);
        assert_eq!(stops.last().map(|stop| stop.scale.as_str()), Some("4"));
    }
}

#[test]
fn a_record_states_its_factor_unless_it_says_otherwise() {
    let stated = record("maker", 1_048_576, r#""llama-cpp""#);
    let derived = format!("{stated}\nscale_stated = false");
    let llama = |table: &ReachTable| {
        offer(
            table,
            &plan(BackendKind::LlamaCpp),
            &facts(),
            Some("Qwen/Flash-Next"),
            false,
        )
        .and_then(|reach| reach.extension)
        .expect("offered")
        .scale_stated
    };
    assert!(llama(&table_of(&[stated.as_str()])));
    assert!(!llama(&table_of(&[derived.as_str()])));
}

// ---- a header that scales on its own ----------------------------------------------------------

fn llama_offer(file: &GgufFacts, args: &[&str]) -> super::context_reach::ContextReach {
    let table = table_of(&[record("maker", 1_048_576, r#""llama-cpp""#).as_str()]);
    let plan = plan_of(&LaunchCommand {
        program: PathBuf::from("engine"),
        args: args.iter().map(ToString::to_string).collect(),
        env: Vec::new(),
        model_key: "m".to_owned(),
        port: Port::from(8081),
        backend: BackendKind::LlamaCpp,
        backend_label: "llama-cpp".to_owned(),
    });
    offer(&table, &plan, file, Some("Qwen/Flash-Next"), false).expect("a length")
}

#[test]
fn a_file_that_already_scales_from_another_original_is_offered_nothing_on_top() {
    // llama.cpp's `--rope-scale` replaces the header's factor: writing x4 from 262,144 over a file
    // whose own scaling starts at 8,192 would silently swap its recipe for the table's.
    let mut file = facts();
    file.rope_original_context = Some(8_192);
    let reach = llama_offer(&file, &[]);
    assert_eq!(reach.family, None, "it is no file of the family as listed");
    assert_eq!(reach.extension, None);
    assert_eq!(
        reach.trained_tokens, 262_144,
        "it ends at the length it states"
    );
}

#[test]
fn a_header_original_that_is_the_familys_own_or_absent_changes_nothing() {
    for original in [None, Some(262_144)] {
        let mut file = facts();
        file.rope_original_context = original;
        let reach = llama_offer(&file, &[]);
        assert!(reach.extension.is_some(), "{original:?}");
        assert_eq!(reach.family.expect("matched").id, "flash");
    }
}

#[test]
fn a_family_with_no_yarn_record_keeps_its_match_whatever_its_header_scales_from() {
    // gpt-oss's files state their own scaling (4,096 to 131,072) and the family only records its
    // length: the guard is for the families that would write a scaling of their own.
    let table = ReachTable::parse(
        r#"schema = 1

[[family]]
id = "oss"
label = "OSS"
trained_context = 131072
repos = ["openai/oss"]

[[family.reach]]
method = "native"
max_context = 131072
engines = ["llama-cpp"]
basis = "maker"
source = "https://example.org/oss"
quote = "131,072"
checked = "2026-11-17"
"#,
    )
    .expect("a table");
    let file = GgufFacts {
        context_length: Some(131_072),
        rope_original_context: Some(4_096),
        ..GgufFacts::default()
    };
    let reach = offer(
        &table,
        &plan(BackendKind::LlamaCpp),
        &file,
        Some("openai/oss"),
        false,
    )
    .expect("a length");
    assert_eq!(reach.family.expect("matched").id, "oss");
}

#[test]
fn rope_words_with_no_original_start_from_the_files_own_original_not_the_familys() {
    // The row says `yarn` at scale 2 and no `--yarn-orig-ctx`: llama.cpp starts from the header's
    // original, else the length the header states. Only where that is the record's original is the
    // row the slider's own words.
    let words = ["--rope-scaling", "yarn", "--rope-scale", "2"];
    assert_eq!(llama_offer(&facts(), &words).row, RopeRow::Managed);
    let table = ReachTable::parse(
        r#"schema = 1

[[family]]
id = "dense"
label = "Dense"
trained_context = 32768
header_context = 40960
repos = ["Qwen/Dense-8B"]

[[family.reach]]
method = "yarn"
max_context = 131072
original_context = 32768
engines = ["llama-cpp"]
basis = "maker"
source = "https://example.org/dense"
quote = "131,072 with YaRN."
checked = "2026-11-17"
"#,
    )
    .expect("a table");
    let file = GgufFacts {
        context_length: Some(40_960),
        ..GgufFacts::default()
    };
    let by_hand = |extra: &[&str]| {
        let mut args = words.to_vec();
        args.extend_from_slice(extra);
        let plan = plan_of(&LaunchCommand {
            program: PathBuf::from("engine"),
            args: args.iter().map(ToString::to_string).collect(),
            env: Vec::new(),
            model_key: "m".to_owned(),
            port: Port::from(8081),
            backend: BackendKind::LlamaCpp,
            backend_label: "llama-cpp".to_owned(),
        });
        offer(&table, &plan, &file, Some("Qwen/Dense-8B"), false)
            .expect("a length")
            .row
    };
    assert_eq!(
        by_hand(&[]),
        RopeRow::Custom,
        "no original: the engine starts from the 40,960 the file states, not the 32,768"
    );
    assert_eq!(
        by_hand(&["--yarn-orig-ctx", "32768"]),
        RopeRow::Managed,
        "with the record's original stated, it is the slider's own"
    );
}

// ---- why there is no extension ----------------------------------------------------------------

#[test]
fn a_family_that_extends_somewhere_says_so_where_this_engine_has_none() {
    let table = table_of(&[record("maker", 1_048_576, r#""llama-cpp""#).as_str()]);
    for kind in [
        BackendKind::Strata,
        BackendKind::Vllm,
        BackendKind::FreeToken,
        BackendKind::Edge0,
        BackendKind::PolyStrata,
        BackendKind::NInfer,
    ] {
        let reach = offer(
            &table,
            &plan(kind),
            &facts(),
            Some("Qwen/Flash-Next"),
            false,
        )
        .expect("a length");
        assert_eq!(reach.extension, None, "{kind:?}");
        assert!(
            reach.family.expect("matched").extends,
            "{kind:?}: the makers' reach is documented, this engine has none of it"
        );
    }
    let llama = offer(
        &table,
        &plan(BackendKind::LlamaCpp),
        &facts(),
        Some("Qwen/Flash-Next"),
        false,
    )
    .expect("a length");
    assert!(llama.extension.is_some() && llama.family.expect("matched").extends);
}
