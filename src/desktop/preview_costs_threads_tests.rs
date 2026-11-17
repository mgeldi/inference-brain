//! The prices of a list priced side by side are the prices of the same candidates priced one at a
//! time, in the order they were sent, and the read of the model file is made once for the list.
//!
//! The fixtures are those of `preview_costs_tests`: the synthetic dense, mixture-of-experts and
//! hybrid files. A list of this size is priced on as many threads as the machine allows (up to
//! four), so the figures must not depend on which thread priced a candidate.

use super::preview_costs::{CostCandidate, CostOption, MAX_COST_CANDIDATES};
use super::preview_costs_tests::{Case, Model, candidate, kv_candidates, placement_candidates};
use crate::launcher::plan::file_facts;

/// More candidates than any thread count the machine has, mixing the options that price, the one
/// that is refused and the one that has no figure.
fn many() -> Vec<CostCandidate> {
    let mut list = kv_candidates();
    list.extend(placement_candidates());
    for (index, depth) in ["1", "2", "3", "4"].into_iter().enumerate() {
        list.push(candidate(
            &format!("depth:{index}"),
            &[
                ("kv.k", "q8_0"),
                ("kv.v", "q8_0"),
                ("speculative.mode", "mtp"),
                ("speculative.depth", depth),
            ],
        ));
    }
    list.push(candidate("not:a-knob", &[("no.such.knob", "1")]));
    assert!(list.len() > 8 && list.len() <= MAX_COST_CANDIDATES);
    list
}

#[test]
fn a_list_priced_together_is_the_candidates_priced_one_at_a_time_in_order() {
    let case = Case::new();
    let list = many();

    let together = case.priced("moe", &list);
    let apart: Vec<CostOption> = list
        .iter()
        .map(|one| {
            case.priced("moe", std::slice::from_ref(one))
                .options
                .remove(0)
        })
        .collect();

    assert_eq!(
        together
            .options
            .iter()
            .map(|o| o.id.as_str())
            .collect::<Vec<_>>(),
        list.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        "one answer per candidate, in the order they were sent"
    );
    assert_eq!(
        together.options, apart,
        "the figure of an option does not depend on what it was priced beside, or on which thread"
    );
}

#[test]
fn the_model_file_is_read_once_for_a_list_priced_on_several_threads() {
    let case = Case::new();
    file_facts::reads();

    case.priced("moe", &many());

    assert_eq!(
        file_facts::reads().len(),
        1,
        "the candidates share the read the row made, whichever threads price them"
    );
}

#[test]
fn a_second_ask_for_the_same_file_reads_nothing_and_answers_the_same() {
    let case = Case::new();
    let first = case.priced("moe", &many());
    file_facts::reads();

    let second = case.priced("moe", &many());

    assert!(
        file_facts::reads().is_empty(),
        "the file's version did not move, so the page's next ask reads no header"
    );
    assert_eq!(first, second, "and the prices are the same");
}

#[test]
fn a_file_that_was_replaced_is_read_again_and_priced_anew() {
    let case = Case::new();
    let before = case.priced("dense", &kv_candidates());
    file_facts::reads();

    // the file of the row is another file now: a different length
    case.overwrite("dense.gguf", Model::Moe);
    let after = case.priced("dense", &kv_candidates());

    assert_eq!(
        file_facts::reads().len(),
        1,
        "a file of another length is read again"
    );
    assert_ne!(
        before.options, after.options,
        "the prices follow the new file, not the memory of the old one"
    );
}
