//! The Folder rule: a released model folder behind a launcher (Edge0).
//!
//! `edge0-infer serve` starts edge0-strata, a Strata fork, with the launch template of the model
//! (`backend_kind::edge0::FIT_EDGE0` quotes it). The placement is therefore the Pack rule's
//! (`launcher::fit::pack`) and this module only reads its figures off a launch whose parts are
//! files of a folder, not tensors of one GGUF:
//!
//! - **The card's part** (`dense`): the skeleton and the dense layers ([`FolderRule::card_files`])
//!   and the D/U projection file the launch's `du=` model option picks (the first of
//!   [`FolderRule::projection_files`] when it states none);
//! - **the draft head**: the template's `--mtp <folder>/mtp`, its two weight files;
//! - **the routed experts**: the expert file, cached on the card by `--expert-cache auto` and held
//!   whole in the engine's resident arena unless the launch's engine words opt out of it
//!   (`--mmap-experts`, `--resident-experts`);
//! - **the per-layer table**: read from the disk (`ple-io=direct`, the default) or locked in RAM
//!   (`ple-io=ram`); `mmap` pages it through the file cache;
//! - **the KV**: the template's int8 cache of the full-attention layers for the launch's context,
//!   with the recurrent state beside it, on the card unless a `--kv-resident` window streams it;
//! - **the reserve**: the launch's `--vram-reserve-mib`, else the engine's default.
//!
//! The engine's words reach it as one `--strata-arg` each, so they are collected in order and read
//! as the engine reads its own command line. A file that is not there, a folder named by a relative
//! path and a model option whose word the rule does not know leave the reading `None`: the verdict
//! is then `unknown`, never a guess.

use super::super::preflight::LaunchFacts;
use crate::backend_kind::fit_rules::{ExpertCache, ExpertHold, FolderRule, PackFigures, PleIo};
use crate::launch::argv;
use crate::launch::estimate::FIXED_MIB;
use std::path::Path;

const BYTES_PER_MIB: u64 = 1_048_576;

/// What a launch of a folder states and what its files weigh, read off the built command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FolderReading {
    /// The files the card holds, bytes.
    pub(crate) card_bytes: u64,
    /// The draft head's files, bytes.
    pub(crate) draft_bytes: u64,
    /// The routed experts, bytes.
    pub(crate) expert_bytes: u64,
    /// The per-layer table, bytes.
    pub(crate) table_bytes: u64,
    /// Where the table is read from.
    pub(crate) table: Option<PleIo>,
    /// The reserve the launch states, MiB.
    pub(crate) reserve_mib: Option<u64>,
    /// The KV window the launch states, tokens.
    pub(crate) kv_resident: Option<u64>,
    /// How the experts the card's cache does not hold stand in system memory.
    pub(crate) hold: Option<ExpertHold>,
}

/// The reading of a launch whose command is `args`: `None` for a command that names no absolute
/// folder, a part whose file is not there, or a model option with a word the rule does not know.
/// **This stats files**, as the draft head's reading does.
pub(crate) fn read(rule: FolderRule, args: &[String]) -> Option<FolderReading> {
    let folder = argv::last_option_value(args, &[rule.model_option])?;
    let folder = Path::new(&folder);
    if !folder.is_absolute() {
        return None;
    }
    let options = model_options(rule, args);
    let projection = match option_word(&options, rule.projection_key) {
        None => rule.projection_files.first()?.1,
        Some(word) => {
            rule.projection_files
                .iter()
                .find(|(stated, _)| *stated == word)?
                .1
        }
    };
    let table = match option_word(&options, rule.table_key) {
        None => Some(rule.table_default),
        Some(word) => PleIo::stated(word),
    };
    let words = engine_words(rule, args);
    let mapped = rule
        .mapped_words
        .iter()
        .any(|word| words.iter().any(|stated| stated == word));
    Some(FolderReading {
        card_bytes: weigh(folder, rule.card_files)?.saturating_add(weigh(folder, &[projection])?),
        draft_bytes: weigh(folder, rule.draft_files)?,
        expert_bytes: weigh(folder, &[rule.expert_file])?,
        table_bytes: weigh(folder, &[rule.table_file])?,
        table,
        reserve_mib: engine_number(&words, rule.reserve_word),
        kv_resident: engine_number(&words, rule.kv_resident_word),
        hold: Some(if mapped {
            ExpertHold::FileCache
        } else {
            ExpertHold::Arena
        }),
    })
}

/// The reading of the launch a folder gets when no source of the launch states an option: the
/// projection file the rule names first, the table as the rule's default reads it, the experts in
/// the resident arena, no KV window, and `reserve_mib` as the reserve. The files weigh what
/// `size_of` says (the sizes a hub lists, for a folder not on the disk yet); `None` when one of the
/// rule's files has no size. **This reads no file**: it is the pure counterpart of [`read`].
pub(crate) fn steady_reading(
    rule: FolderRule,
    reserve_mib: u64,
    size_of: impl Fn(&str) -> Option<u64>,
) -> Option<FolderReading> {
    let weigh = |files: &[&str]| {
        files.iter().try_fold(0_u64, |total, file| {
            Some(total.saturating_add(size_of(file)?))
        })
    };
    let projection = rule.projection_files.first()?.1;
    Some(FolderReading {
        card_bytes: weigh(rule.card_files)?.saturating_add(weigh(&[projection])?),
        draft_bytes: weigh(rule.draft_files)?,
        expert_bytes: weigh(&[rule.expert_file])?,
        table_bytes: weigh(&[rule.table_file])?,
        table: Some(rule.table_default),
        reserve_mib: Some(reserve_mib),
        kv_resident: None,
        hold: Some(ExpertHold::Arena),
    })
}

/// The Pack rule's figures of a launch read as [`read`] read it, at the launch's context; `None`
/// for a launch with no reading.
pub(crate) fn figures(rule: FolderRule, facts: &LaunchFacts) -> Option<PackFigures> {
    Some(figures_of(rule, facts.flags.folder?, facts.tokens))
}

/// The Pack rule's figures of the `reading` of a folder at `tokens` of context: the pure part of
/// [`figures`], which a folder that is not on the disk yet is judged by (`steady_reading`).
pub(crate) fn figures_of(rule: FolderRule, reading: FolderReading, tokens: u64) -> PackFigures {
    let mib = |bytes: u64| bytes / BYTES_PER_MIB;
    let kv = |tokens: u64| {
        mib(tokens.saturating_mul(rule.kv_bytes_per_token)).saturating_add(rule.state_mib)
    };
    let (kv_window_mib, kv_pinned_mib) = match reading.kv_resident {
        Some(window) if window > 0 && window < tokens => (kv(window), kv(tokens)),
        _ => (kv(tokens), 0),
    };
    PackFigures {
        dense_mib: Some(mib(reading.card_bytes)),
        expert_mib: Some(mib(reading.expert_bytes)),
        table_mib: Some(mib(reading.table_bytes)),
        kv_window_mib: Some(kv_window_mib),
        kv_pinned_mib: Some(kv_pinned_mib),
        reserve_mib: reading.reserve_mib,
        default_reserve_mib: Some(rule.default_reserve_mib),
        projector_mib: Some(0),
        draft_mib: Some(mib(reading.draft_bytes)),
        expert_cache: Some(ExpertCache::Auto),
        hold: reading.hold.unwrap_or(ExpertHold::Arena),
        ple_io: reading.table,
        allowance_mib: FIXED_MIB,
        engine_host_mib: rule.engine_host_mib,
    }
}

/// The `key=value` words of the launcher's model option, in order.
fn model_options(rule: FolderRule, args: &[String]) -> Vec<&str> {
    argv::option_occurrences(args, &[rule.model_options])
        .into_iter()
        .filter_map(|(_, value)| value)
        .collect()
}

/// The word the last `key=` states, as the launcher reads its options in order.
fn option_word<'a>(options: &[&'a str], key: &str) -> Option<&'a str> {
    options.iter().rev().find_map(|option| {
        option
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
    })
}

/// The engine's own command line as the launcher hands it on: one word per wrapper option.
fn engine_words(rule: FolderRule, args: &[String]) -> Vec<String> {
    argv::option_occurrences(args, &[rule.engine_word])
        .into_iter()
        .filter_map(|(_, value)| value.map(str::to_owned))
        .collect()
}

/// The whole number the last `word` of the engine's command line states.
fn engine_number(words: &[String], word: &str) -> Option<u64> {
    argv::last_option_value(words, &[word])?.parse().ok()
}

/// The bytes of `files` in `folder`; `None` when one is not a file that can be read.
fn weigh(folder: &Path, files: &[&str]) -> Option<u64> {
    files.iter().try_fold(0_u64, |total, file| {
        let metadata = std::fs::metadata(folder.join(file)).ok()?;
        metadata
            .is_file()
            .then(|| total.saturating_add(metadata.len()))
    })
}
