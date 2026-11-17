//! The images word of a row whose engine takes it behind a wrapper option: Edge0 states images with
//! `--strata-arg --vision` in the row's `args`, because `edge0-infer serve` has no option of its own
//! for them and hands the words behind `--strata-arg` to the engine
//! (`VisionSwitch::ProjectorInTemplate`).
//!
//! Two plain functions over a row's arguments: [`with_flag`] adds the pair when the row does not
//! state the flag, and [`without_flag`] takes every occurrence out. What "states the flag" means is
//! not decided here: `launch::vision::states_images` answers it for the launch, the launcher's
//! reader template and this edit alike, over `launch::argv::wrapper_words` (the wrapper carries its
//! word as the next argument or inline, `--strata-arg=--vision`; a **bare** `--vision` is no word
//! of the engine, which `edge0-infer` would refuse, and states nothing). No other argument moves:
//! the other words behind the wrapper (`--strata-arg --vram-reserve-mib --strata-arg 4096`) stay
//! where they stand, in the order they had.

use crate::backend_kind::vision::TemplateReader;
use crate::launch::argv::{wrapped_flags, wrapper_words};
use crate::launch::vision::states_images;

/// `args` with the pair `wrapper flag` appended, unless they state the flag already. A wrapper
/// that stands last with nothing behind it takes the flag as its word, so the pair is never read
/// the other way round (`--strata-arg --strata-arg`, then a flag nobody carries).
pub(crate) fn with_flag(mut args: Vec<String>, reader: &TemplateReader) -> Vec<String> {
    if states_images(reader, &args) {
        return args;
    }
    let dangling = wrapper_words(&args, reader.wrapper)
        .last()
        .is_some_and(|carried| carried.word.is_none() && carried.start + 1 == args.len());
    if !dangling {
        args.push(reader.wrapper.to_owned());
    }
    args.push(reader.flag.to_owned());
    args
}

/// `args` without any occurrence of the flag behind the wrapper; every other argument stays.
pub(crate) fn without_flag(args: Vec<String>, reader: &TemplateReader) -> Vec<String> {
    let taken: Vec<_> = wrapped_flags(&args, reader.wrapper, &[reader.flag])
        .iter()
        .map(|found| found.start..found.start + found.len)
        .collect();
    if taken.is_empty() {
        return args;
    }
    args.into_iter()
        .enumerate()
        .filter(|(at, _)| !taken.iter().any(|span| span.contains(at)))
        .map(|(_, arg)| arg)
        .collect()
}
