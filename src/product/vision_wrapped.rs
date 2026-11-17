//! The images word of a row whose engine takes it behind a wrapper option: Edge0 states images with
//! `--strata-arg --vision` in the row's `args`, because `edge0-infer serve` has no option of its own
//! for them and hands the words behind `--strata-arg` to the engine
//! (`VisionSwitch::ProjectorInTemplate`).
//!
//! Three plain functions over a row's arguments, the same reading everywhere: [`states`] says
//! whether the arguments carry the flag behind the wrapper, [`with_flag`] adds the pair when it is
//! not there, and [`without_flag`] takes every occurrence out. A **bare** `--vision` is no such
//! word (the server `edge0-infer` would refuse it, and the launch does not read it as images), so
//! none of the three looks at one, and no other argument moves: the other words behind the wrapper
//! (`--strata-arg --vram-reserve-mib --strata-arg 4096`) stay where they stand, in the order they
//! had. The wrapper may carry its word as the next argument or inline (`--strata-arg=--vision`),
//! as the launch reads it.

use crate::backend_kind::vision::TemplateReader;

/// One occurrence of the flag behind the wrapper: where it starts and how many arguments it takes.
#[derive(Debug, PartialEq, Eq)]
struct Occurrence {
    start: usize,
    len: usize,
}

/// Every word the wrapper carries, in order: the index of its argument, how many arguments it takes
/// (the wrapper and its word, or the one inline argument) and the word, `None` for a wrapper that
/// is the last argument and carries nothing.
fn words<'a>(args: &'a [String], wrapper: &str) -> Vec<(usize, usize, Option<&'a str>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        if arg == wrapper {
            let word = args.get(at + 1).map(String::as_str);
            found.push((at, 1 + usize::from(word.is_some()), word));
            at += 1 + usize::from(word.is_some());
        } else if let Some(word) = arg
            .strip_prefix(wrapper)
            .and_then(|rest| rest.strip_prefix('='))
        {
            found.push((at, 1, Some(word)));
            at += 1;
        } else {
            at += 1;
        }
    }
    found
}

/// The occurrences of the flag that `reader` declares among the words its wrapper carries.
fn occurrences(args: &[String], reader: &TemplateReader) -> Vec<Occurrence> {
    words(args, reader.wrapper)
        .into_iter()
        .filter(|(_, _, word)| *word == Some(reader.flag))
        .map(|(start, len, _)| Occurrence { start, len })
        .collect()
}

/// Whether `args` carry the flag behind the wrapper.
pub(crate) fn states(args: &[String], reader: &TemplateReader) -> bool {
    !occurrences(args, reader).is_empty()
}

/// `args` with the pair `wrapper flag` appended, unless they carry the flag already. A wrapper
/// that stands last with nothing behind it takes the flag as its word, so the pair is never read
/// the other way round (`--strata-arg --strata-arg`, then a flag nobody carries).
pub(crate) fn with_flag(mut args: Vec<String>, reader: &TemplateReader) -> Vec<String> {
    if states(&args, reader) {
        return args;
    }
    let dangling = words(&args, reader.wrapper)
        .last()
        .is_some_and(|(at, _, word)| word.is_none() && *at + 1 == args.len());
    if !dangling {
        args.push(reader.wrapper.to_owned());
    }
    args.push(reader.flag.to_owned());
    args
}

/// `args` without any occurrence of the flag behind the wrapper; every other argument stays.
pub(crate) fn without_flag(args: Vec<String>, reader: &TemplateReader) -> Vec<String> {
    let taken = occurrences(&args, reader);
    if taken.is_empty() {
        return args;
    }
    args.into_iter()
        .enumerate()
        .filter(|(at, _)| {
            !taken
                .iter()
                .any(|found| (found.start..found.start + found.len).contains(at))
        })
        .map(|(_, arg)| arg)
        .collect()
}
