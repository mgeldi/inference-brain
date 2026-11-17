//! What a `yarn` row that states no `--yarn-orig-ctx` starts from, per engine: llama.cpp from the
//! header's original context, else the length the header states; Strata from the header's, else
//! the 262,144 it compiles in (`rope_scaling.hpp` `orig_ctx`, `generate.cpp`: the flag, else the
//! header key, else that figure, read at its release 0.1.59), never from the length the header
//! states. The row's reading (`offer`) and the ceiling (`max_context::of_plan`) both follow it.
//! Synthetic tables and files: nothing here reads the shipped table or a model.

use super::context_reach::table::ReachTable;
use super::context_reach::{RopeRow, offer};
use super::max_context;
use crate::backend_kind::BackendKind;
use crate::launch::LaunchCommand;
use crate::launch::plan::LaunchPlan;
use crate::model_file::gguf::GgufFacts;
use crate::testkit::plan_of;
use crate::units::Port;
use std::path::PathBuf;

/// The words the slider writes at its first stop, less the original length.
const SCALE_TWO: [&str; 4] = ["--rope-scaling", "yarn", "--rope-scale", "2"];

/// A family the makers train at `trained` tokens (its files state `header`), with a `yarn` record
/// from `trained` that both engines list.
fn table(trained: u64, header: u64, max: u64) -> ReachTable {
    let text = format!(
        r#"schema = 1

[[family]]
id = "synthetic"
label = "Synthetic"
trained_context = {trained}
header_context = {header}
repos = ["example/Synthetic"]

[[family.reach]]
method = "yarn"
max_context = {max}
original_context = {trained}
engines = ["llama-cpp", "strata"]
basis = "maker"
source = "https://example.org/synthetic"
quote = "A sentence."
checked = "2026-11-17"
"#
    );
    ReachTable::parse(&text).unwrap_or_else(|error| panic!("{error}"))
}

fn file(context: u64, original: Option<u64>) -> GgufFacts {
    GgufFacts {
        context_length: Some(context),
        rope_original_context: original,
        ..GgufFacts::default()
    }
}

fn plan(kind: BackendKind, words: &[&str], extra: &[&str]) -> LaunchPlan {
    plan_of(&LaunchCommand {
        program: PathBuf::from("engine"),
        args: words.iter().chain(extra).map(ToString::to_string).collect(),
        env: Vec::new(),
        model_key: "m".to_owned(),
        port: Port::from(8081),
        backend: kind,
        backend_label: kind.as_str().to_owned(),
    })
}

fn row(table: &ReachTable, kind: BackendKind, file: &GgufFacts, extra: &[&str]) -> RopeRow {
    let plan = plan(kind, &SCALE_TWO, extra);
    offer(table, &plan, file, Some("example/Synthetic"), false)
        .expect("the file states a length")
        .row
}

#[test]
fn a_strata_row_with_no_original_starts_from_262144_not_from_the_files_length() {
    // The file states 131,072 and the record scales from it. llama.cpp starts the row from that
    // length, so `yarn` at 2 is the slider's own words; Strata starts from 262,144, so the same
    // words run from a length the record does not describe.
    let table = table(131_072, 131_072, 524_288);
    let file = file(131_072, None);
    assert_eq!(
        row(&table, BackendKind::LlamaCpp, &file, &[]),
        RopeRow::Managed
    );
    assert_eq!(
        row(&table, BackendKind::Strata, &file, &[]),
        RopeRow::Custom
    );
    assert_eq!(
        row(
            &table,
            BackendKind::Strata,
            &file,
            &["--yarn-orig-ctx", "131072"]
        ),
        RopeRow::Managed,
        "stated, the original is the record's"
    );
}

#[test]
fn a_strata_row_is_the_slider_s_own_where_the_files_length_is_not_the_original_it_starts_from() {
    // Qwen3's case turned around: the file states 524,288 and the makers train at 262,144. llama.cpp
    // would start the row from the file's length; Strata starts it from its 262,144.
    let table = table(262_144, 524_288, 1_048_576);
    let file = file(524_288, None);
    assert_eq!(
        row(&table, BackendKind::LlamaCpp, &file, &[]),
        RopeRow::Custom
    );
    let at_four = |kind| {
        let plan = plan(kind, &["--rope-scaling", "yarn", "--rope-scale", "4"], &[]);
        offer(&table, &plan, &file, Some("example/Synthetic"), false)
            .expect("the file states a length")
            .row
    };
    assert_eq!(at_four(BackendKind::Strata), RopeRow::Managed);
    assert_eq!(at_four(BackendKind::LlamaCpp), RopeRow::Custom);
}

#[test]
fn a_file_that_states_its_own_original_starts_a_strata_row_there() {
    // The engine reads `<arch>.rope.scaling.original_context_length` before its own 262,144.
    let table = table(131_072, 131_072, 524_288);
    assert_eq!(
        row(
            &table,
            BackendKind::Strata,
            &file(131_072, Some(131_072)),
            &[]
        ),
        RopeRow::Managed
    );
}

#[test]
fn the_ceiling_of_a_strata_row_with_no_original_scales_from_262144() {
    let file = file(131_072, None);
    let ceiling = |kind| {
        max_context::of_plan(&plan(kind, &SCALE_TWO, &[]), &file).expect("the file states a length")
    };
    let llama = ceiling(BackendKind::LlamaCpp);
    assert_eq!(
        (llama.tokens, llama.widened_by_rope_scaling),
        (262_144, true),
        "llama.cpp: 2 x the 131,072 the file states"
    );
    let strata = ceiling(BackendKind::Strata);
    assert_eq!(
        (strata.tokens, strata.widened_by_rope_scaling),
        (524_288, true),
        "Strata: 2 x its own 262,144"
    );
    let own = max_context::of_plan(
        &plan(BackendKind::Strata, &SCALE_TWO, &[]),
        &self::file(131_072, Some(65_536)),
    )
    .expect("the file states a length");
    assert_eq!(own.tokens, 131_072, "the header's original comes first");
}
