//! The ledger of the verdicts (`model_fit::FitLedger`) counts every part of a row's `fit`.
//!
//! The revision the dashboard serves for the model list is the cache's plus the passes that
//! changed a verdict or a rate, so that the desktop shell, which sends its window the list only
//! when that number moves, never leaves a window showing a verdict the daemon has changed. The
//! walk here changes each key of a `fit` in turn and requires the generation to move; the keys are
//! read off the serialization of a `fit` that has every one, so a part added to `FitDto` fails the
//! walk until a change of it is listed.

use super::model_fit::FitLedger;
use crate::protocol::models::{
    FitCommitDto, FitDto, FitReserveDto, FitSplitDto, FitVerdict, ModelRowDto,
};
use serde_json::Value;
use std::collections::BTreeSet;

fn judged(fit: FitDto) -> ModelRowDto {
    ModelRowDto {
        key: "m".to_owned(),
        fit: Some(fit),
        ..ModelRowDto::default()
    }
}

/// A `fit` with every part the wire has.
fn full() -> FitDto {
    FitDto {
        verdict: FitVerdict::Gpu,
        split: Some(FitSplitDto {
            weights_gpu_mib: Some(1_000),
            weights_ram_mib: Some(0),
            kv_mib: Some(200),
            projector_mib: Some(0),
            overhead_mib: Some(2_048),
        }),
        commit_tight: Some(FitCommitDto {
            needs_mib: 10,
            free_mib: 5,
        }),
        reserve_short: Some(FitReserveDto {
            stated_mib: 1_500,
            floor_mib: 2_037,
        }),
    }
}

/// The one change of a `fit` that moves the part named `key`.
fn changed(key: &str, mut fit: FitDto) -> FitDto {
    match key {
        "verdict" => fit.verdict = FitVerdict::DoesNotFit,
        "split" => {
            fit.split = fit.split.map(|split| FitSplitDto {
                kv_mib: Some(201),
                ..split
            })
        }
        "commit_tight" => fit.commit_tight = None,
        "reserve_short" => fit.reserve_short = None,
        other => panic!(
            "`{other}` is a part of a `fit` that no change here moves: the ledger must count it, and this walk must change it"
        ),
    }
    fit
}

fn generation_after(before: FitDto, after: FitDto) -> (u64, u64) {
    let mut ledger = FitLedger::default();
    ledger.note(&[judged(before)]);
    let first = ledger.generation();
    ledger.note(&[judged(after)]);
    (first, ledger.generation())
}

#[test]
fn every_part_of_a_fit_the_wire_has_moves_the_generation_when_it_changes() {
    let wire = serde_json::to_value(full()).expect("a fit is JSON");
    let keys: BTreeSet<String> = wire
        .as_object()
        .expect("a fit is an object")
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        keys,
        ["commit_tight", "reserve_short", "split", "verdict"]
            .map(String::from)
            .into_iter()
            .collect(),
        "a part of a `fit` that the walk does not know"
    );
    for key in &keys {
        let (first, second) = generation_after(full(), changed(key, full()));
        assert_eq!(
            second,
            first + 1,
            "a change of `{key}` is a pass that changed a verdict: the revision must move"
        );
    }
}

/// `full()` with the host's free commit at `free_mib`.
fn with_free_commit(free_mib: u64) -> FitDto {
    FitDto {
        commit_tight: Some(FitCommitDto {
            needs_mib: 10_000,
            free_mib,
        }),
        ..full()
    }
}

#[test]
fn the_free_commit_moves_the_generation_by_the_whole_gigabyte_a_client_words() {
    // The host's free commit moves with every allocation it makes: a pass that sees 7 GiB and a
    // few MiB, then a few MiB more, then less, says the same words ("Windows can provide 7 GB").
    for (before, after) in [(7_200, 7_201), (7_168, 8_191), (8_191, 7_168)] {
        let (first, second) = generation_after(with_free_commit(before), with_free_commit(after));
        assert_eq!(
            second, first,
            "{before} MiB and {after} MiB free are the same words, so the same list"
        );
    }
    // A whole GiB more or less is another word, up or down.
    for (before, after) in [(7_168, 8_192), (8_192, 7_191), (1_023, 1_024)] {
        let (first, second) = generation_after(with_free_commit(before), with_free_commit(after));
        assert_eq!(
            second,
            first + 1,
            "{before} MiB and {after} MiB free are different words"
        );
    }
    // What the launch charges stands in the words as well, to the MiB: it moves with the launch.
    let mut needs_more = with_free_commit(7_200);
    needs_more.commit_tight = needs_more.commit_tight.map(|tight| FitCommitDto {
        needs_mib: tight.needs_mib + 1,
        ..tight
    });
    let (first, second) = generation_after(with_free_commit(7_200), needs_more);
    assert_eq!(second, first + 1, "the need is not rounded");
}

#[test]
fn every_part_of_a_split_moves_the_generation_when_it_changes() {
    let split = serde_json::to_value(full().split).expect("a split is JSON");
    let keys: Vec<String> = split
        .as_object()
        .expect("a split is an object")
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        keys.len(),
        5,
        "a part of a split that the walk does not know"
    );
    for key in keys {
        let mut edited: Value = split.clone();
        edited[&key] = Value::from(9_999);
        let moved = FitDto {
            split: Some(serde_json::from_value(edited).expect("a split reads back")),
            ..full()
        };
        let (first, second) = generation_after(full(), moved);
        assert_eq!(second, first + 1, "a change of the split's `{key}`");
    }
}

#[test]
fn the_same_verdicts_again_leave_the_generation_where_it_was() {
    let mut ledger = FitLedger::default();
    ledger.note(&[judged(full())]);
    let held = ledger.generation();
    for _ in 0..3 {
        ledger.note(&[judged(full())]);
    }
    assert_eq!(ledger.generation(), held, "nothing a card reading can move");
}

#[test]
fn a_row_with_no_fit_is_an_unjudged_row_and_a_row_gained_or_lost_is_a_change() {
    let mut ledger = FitLedger::default();
    let bare = ModelRowDto::default();
    ledger.note(std::slice::from_ref(&bare));
    let first = ledger.generation();
    ledger.note(&[ModelRowDto {
        fit: Some(FitDto::default()),
        ..bare.clone()
    }]);
    assert_eq!(
        ledger.generation(),
        first,
        "no `fit` and an `unknown` one with no parts are the same word"
    );
    ledger.note(&[bare.clone(), bare]);
    assert_eq!(ledger.generation(), first + 1, "another number of rows");
}
