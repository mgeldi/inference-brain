//! The launch rules that need a fact of the model file: R-02 and R-10, judged as warnings.
//!
//! Start at `findings`: the resolved plan and the GGUF facts of the file that launch names, and
//! the findings of the engine's file rules it breaks. `wants` is the other half: how far into the
//! file those rules could look for this launch, `None` when none of them can fire, so that a
//! caller reads no file the rules have no use for. The findings are kept on the plan beside the
//! findings of its arguments (`LaunchPlan::record_file_rule_findings`) and reported by the
//! callers that read the file (`ib doctor`, `ib dry-run`, `ib launch`); they change nothing about
//! the launch, which is what it has always done. Judging reads no file: that is the caller's.
//!
//! The rules are data (`EngineSpec::file_rules`): the fields they read of the launch, the words
//! that turn them on, and the cache types (`EngineSpec::kv_types`, whose rows hold the
//! quantisation block and the size the engine pads a head to). A fact the
//! file does not state makes **no** finding: the state is unknown, never "missing", and a row
//! whose artifact is missing, is not a GGUF, or cannot be read says nothing at all.
//!
//! A leaf of the launch types: it names `backend_kind`, `model_file` and the plan it judges.

use super::knobs::{Finding, Reading, as_read};
use super::plan::LaunchPlan;
use super::resolve;
use crate::backend_kind::knobs::{Cond, ElementBytes, FileRule, KvTypeBytes};
use crate::model_file::gguf::{GgufFacts, Want};

/// The findings of the file rules of `plan`'s engine, over its resolved launch and `facts`: in
/// the order the engine declares the rules, and never the same finding twice.
pub(crate) fn findings(plan: &LaunchPlan, facts: &GgufFacts) -> Vec<Finding> {
    let readings = &plan.knobs().readings;
    let args = as_read(plan.spec(), &plan.built().args);
    let mut found: Vec<Finding> = Vec::new();
    for rule in plan.spec().file_rules {
        let broken = match rule {
            FileRule::CacheBlockDividesHead { .. } => cache_block(rule, readings, &args, facts),
            FileRule::SpeculativeNeedsFileHead { .. } => {
                speculative_head(rule, readings, &args, facts)
            }
        };
        for finding in broken {
            if !found.contains(&finding) {
                found.push(finding);
            }
        }
    }
    found
}

/// How far into the model file the file rules of `plan`'s engine could look for this launch:
/// the metadata for a launch that states a K/V cache type, the tensor names too for one that asks
/// for an MTP head from the main file, and `None` for a launch no rule can fire on, whose file
/// is then not worth reading.
pub(crate) fn wants(plan: &LaunchPlan) -> Option<Want> {
    let readings = &plan.knobs().readings;
    let args = as_read(plan.spec(), &plan.built().args);
    plan.spec()
        .file_rules
        .iter()
        .filter_map(|rule| needed(rule, readings, &args))
        .max()
}

/// How far into the file `rule` could look for a launch with these readings and arguments.
fn needed(rule: &FileRule, readings: &[Reading], args: &[String]) -> Option<Want> {
    match rule {
        FileRule::CacheBlockDividesHead { k, v, .. } => [k, v]
            .into_iter()
            .any(|cond| resolve::states(readings, args, cond).is_some())
            .then_some(Want::Metadata),
        FileRule::SpeculativeNeedsFileHead { .. } => {
            asks_for_head(rule, readings, args).then_some(Want::TensorNames)
        }
    }
}

/// Which side of a cache type's row a field of the cache knob states: the key's block or the
/// value's.
type BlockOf = fn(&KvTypeBytes) -> ElementBytes;

/// R-02: the block of each cache type the launch states must divide the attention head the file
/// states. K and V are the two fields, and each of them at fault is a finding.
fn cache_block(
    rule: &FileRule,
    readings: &[Reading],
    args: &[String],
    facts: &GgufFacts,
) -> Vec<Finding> {
    let FileRule::CacheBlockDividesHead { k, v, .. } = rule else {
        return Vec::new();
    };
    let sides: [(Cond, Option<u64>, BlockOf); 2] = [
        (*k, facts.key_head_size(), |row| row.k),
        (*v, facts.value_head_size(), |row| row.v),
    ];
    sides
        .into_iter()
        .filter_map(|(cond, head, side)| {
            let head = head?;
            let (value, block) = offending(rule, readings, args, (&cond, side), head)?;
            Some(Finding {
                rule: rule.id(),
                why: rule.why(),
                detail: format!("head size {head} is not a multiple of {value}'s block of {block}"),
            })
        })
        .collect()
}

/// The cache type the launch states under the field of `side`, with the block of it that does not
/// divide `head`: nothing for a type the launch leaves unset and for a type whose block the rule
/// does not know. The head itself is judged by the caller, which has `None` for a file that
/// states none. The type is found by its word exactly as the engine matches it.
fn offending(
    rule: &FileRule,
    readings: &[Reading],
    args: &[String],
    side: (&Cond, BlockOf),
    head: u64,
) -> Option<(String, u64)> {
    let FileRule::CacheBlockDividesHead { blocks, .. } = rule else {
        return None;
    };
    let (cond, block_of) = side;
    let value = resolve::states(readings, args, cond)?;
    let row = blocks.iter().find(|row| row.name == value)?;
    let block = block_of(row).elements;
    // A type that pads the head (the `turbo*` types) quantises the padded one, and the block
    // divides that. Any other type quantises the head as the file states it.
    let padded = head
        .checked_next_multiple_of(row.pads_head_to)
        .unwrap_or(head);
    (!padded.is_multiple_of(block)).then_some((value, block))
}

/// R-10: the launch asks for speculative decoding by MTP, which runs a head that lives in the
/// weights. Only a file that has said there is no head makes a finding.
fn speculative_head(
    rule: &FileRule,
    readings: &[Reading],
    args: &[String],
    facts: &GgufFacts,
) -> Vec<Finding> {
    if !asks_for_head(rule, readings, args) || facts.has_mtp_head() != Some(false) {
        return Vec::new();
    }
    vec![Finding {
        rule: rule.id(),
        why: rule.why(),
        detail:
            "the file states no `nextn_predict_layers` and its tensors hold no `blk.N.nextn.*` head"
                .to_owned(),
    }]
}

/// Whether the launch asks the main file for the head `rule` names: it states the method, and
/// states no file of its own to take the head from.
fn asks_for_head(rule: &FileRule, readings: &[Reading], args: &[String]) -> bool {
    let FileRule::SpeculativeNeedsFileHead { when, unless, .. } = rule else {
        return false;
    };
    resolve::holds(readings, args, when)
        && !unless
            .iter()
            .any(|cond| resolve::holds(readings, args, cond))
}
