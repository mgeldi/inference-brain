//! Helpers over the option lists a launch carries: matching, filtering and reading
//! `--flag value` and `--flag=value` forms, and writing the options of a request's JSON
//! parameters.

use crate::config::HostSettings;
use crate::platform::machine;
use serde_json::{Map, Value};

/// A request parameter that is not of the JSON type its option takes. The text names the
/// parameter and the type only; the caller says which request it belongs to.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("`{key}` must be {expected}")]
pub(crate) struct ParamTypeError {
    pub key: String,
    /// The type, as a phrase that follows "must be".
    pub expected: &'static str,
}

/// The options a preset with any argument takes the place of in the row (D1): the output length
/// and the batch sizes. The row's context options go with them, for the adapter's own.
pub(crate) const PRESET_REPLACED_OPTIONS: [&str; 7] = [
    "-n",
    "--predict",
    "--n-predict",
    "-b",
    "--batch-size",
    "-ub",
    "--ubatch-size",
];

/// [`filter_options`] for the options a launch with a preset takes out of the row: the context
/// options and [`PRESET_REPLACED_OPTIONS`], saying which it took.
pub(crate) fn split_conflicting_args(args: &[String]) -> Split {
    let conflicts: Vec<&str> = CONTEXT_OPTIONS
        .iter()
        .chain(&PRESET_REPLACED_OPTIONS)
        .copied()
        .collect();
    split_options(args, &conflicts)
}

pub(crate) const CONTEXT_OPTIONS: [&str; 3] = ["-c", "--ctx-size", "--ctx_size"];
pub(crate) const THREAD_OPTIONS: [&str; 2] = ["-t", "--threads"];
pub(crate) const THREAD_BATCH_OPTIONS: [&str; 2] = ["-tb", "--threads-batch"];

/// Adds `-t` and `-tb` unless the arguments or the request carry them: the host's settings, else
/// a thread per physical core, else (a host that does not say its cores) nothing. The host is
/// asked only when an option is missing.
pub(crate) fn add_default_thread_args(
    args: &mut Vec<String>,
    extra_args: &[String],
    host: &HostSettings,
) {
    let carried =
        |options: &[&str]| has_any_option(args, options) || has_any_option(extra_args, options);
    let (threads, batch) = (!carried(&THREAD_OPTIONS), !carried(&THREAD_BATCH_OPTIONS));
    if !(threads || batch) {
        return;
    }
    let Some((default_threads, default_batch)) = host.thread_defaults(machine::physical_cores)
    else {
        return;
    };
    if threads {
        args.push("-t".to_string());
        args.push(default_threads.to_string());
    }
    if batch {
        args.push("-tb".to_string());
        args.push(default_batch.to_string());
    }
}

/// True when `arg` is `option` itself or an inline `option=value` form.
pub(crate) fn matches_option(arg: &str, option: &str) -> bool {
    arg == option
        || arg
            .strip_prefix(option)
            .is_some_and(|rest| rest.starts_with('='))
}

/// `args` without the occurrences of `options`: `--flag value` goes with its value,
/// `--flag=value` is one argument.
pub(crate) fn filter_options(args: &[String], options: &[&str]) -> Vec<String> {
    split_options(args, options).kept
}

/// What taking some options out of an argument list left, and what it took.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Split {
    /// The arguments that stay, in order.
    pub(crate) kept: Vec<String>,
    /// The option of each occurrence that was taken, as `options` spells it, in the order the
    /// arguments had them. A value goes with its option and is not named.
    pub(crate) removed: Vec<String>,
}

/// [`filter_options`], saying which options it took out.
pub(crate) fn split_options(args: &[String], options: &[&str]) -> Split {
    let mut split = Split {
        kept: Vec::new(),
        removed: Vec::new(),
    };
    let mut index = 0usize;
    while let Some(arg) = args.get(index) {
        if let Some(option) = options.iter().find(|option| matches_option(arg, option)) {
            split.removed.push((*option).to_owned());
            index += 1 + usize::from(!arg.contains('='));
        } else {
            split.kept.push(arg.clone());
            index += 1;
        }
    }
    split
}

/// What `arg` says about the option `name`: nothing (`None`), `name value` (the value is the
/// next argument, when there is one) or `name=value`.
fn value_of<'a>(arg: &'a str, next: Option<&'a String>, name: &str) -> Option<Option<&'a str>> {
    if arg == name {
        return Some(next.map(String::as_str));
    }
    arg.strip_prefix(name)?.strip_prefix('=').map(Some)
}

/// Every occurrence of any of `names`, in argument order, as the index of its argument and its
/// value; `None` for one that is the last argument and has nothing after it.
pub(crate) fn option_occurrences<'a>(
    args: &'a [String],
    names: &[&str],
) -> Vec<(usize, Option<&'a str>)> {
    let mut found = Vec::new();
    for (index, arg) in args.iter().enumerate() {
        let value = names
            .iter()
            .find_map(|name| value_of(arg, args.get(index + 1), name));
        if let Some(value) = value {
            found.push((index, value));
        }
    }
    found
}

/// One word an engine's command line carries behind a wrapper option (`--strata-arg --vision`, or
/// inline `--strata-arg=--vision`): where it starts, how many arguments it takes and the word.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WrapperWord<'a> {
    /// The index of the argument that carries the word: the wrapper, or the inline form.
    pub(crate) start: usize,
    /// The arguments the word takes: the wrapper and the word behind it, or the one inline argument
    /// (a wrapper that stands last carries no word and takes one).
    pub(crate) len: usize,
    /// The word, `None` for a wrapper with nothing behind it.
    pub(crate) word: Option<&'a str>,
}

/// Every word `wrapper` carries, in argument order, read as the engine's parser reads the line: a
/// `wrapper` takes the argument behind it whatever it is (`--strata-arg --strata-arg --vision`
/// carries the word `--strata-arg`, and the `--vision` after it is nobody's word), `wrapper=word` is
/// one argument, and the same word without its wrapper is no word at all. This is the one reading
/// of such a line: the launch, the knobs and the product's edit of a row all go through it.
pub(crate) fn wrapper_words<'a>(args: &'a [String], wrapper: &str) -> Vec<WrapperWord<'a>> {
    let mut found = Vec::new();
    let mut start = 0;
    while let Some(arg) = args.get(start) {
        let Some(word) = value_of(arg, args.get(start + 1), wrapper) else {
            start += 1;
            continue;
        };
        let len = if arg == wrapper && word.is_some() {
            2
        } else {
            1
        };
        found.push(WrapperWord { start, len, word });
        start += len;
    }
    found
}

/// The words of `wrapper` that are one of `flags`, for a flag that takes no value of its own.
pub(crate) fn wrapped_flags<'a>(
    args: &'a [String],
    wrapper: &str,
    flags: &[&str],
) -> Vec<WrapperWord<'a>> {
    let mut words = wrapper_words(args, wrapper);
    words.retain(|carried| carried.word.is_some_and(|word| flags.contains(&word)));
    words
}

/// One occurrence of a flag inside a wrapper option (`--strata-arg --reasoning-effort --strata-arg
/// low`): where it starts, how many arguments it takes and the word it carries.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WrappedOccurrence<'a> {
    /// The index of the wrapper that carries the flag.
    pub(crate) start: usize,
    /// The arguments the occurrence takes: the flag's, and its value's when it has one.
    pub(crate) len: usize,
    /// The word behind the flag, carried by the next wrapper; `None` for a flag with no such word.
    pub(crate) value: Option<&'a str>,
}

/// Every occurrence of any of `flags` among the words `wrapper` carries, in argument order, for a
/// flag that takes a value: its value is the word the next `wrapper` carries right behind it.
pub(crate) fn wrapped_occurrences<'a>(
    args: &'a [String],
    wrapper: &str,
    flags: &[&str],
) -> Vec<WrappedOccurrence<'a>> {
    let words = wrapper_words(args, wrapper);
    let mut found = Vec::new();
    for (index, carried) in words.iter().enumerate() {
        if !carried.word.is_some_and(|word| flags.contains(&word)) {
            continue;
        }
        let behind = words
            .get(index + 1)
            .filter(|next| next.start == carried.start + carried.len && next.word.is_some());
        found.push(WrappedOccurrence {
            start: carried.start,
            len: carried.len + behind.map_or(0, |next| next.len),
            value: behind.and_then(|next| next.word),
        });
    }
    found
}

/// The first occurrence of any of `options`.
pub(crate) fn option_value(args: &[String], options: &[&str]) -> Option<String> {
    let (_, value) = *option_occurrences(args, options).first()?;
    value.map(str::to_owned)
}

/// The last occurrence of any of `options`: what a server that reads its arguments in order
/// ends up using. An occurrence with no value after it has none (`None`); see
/// [`last_stated_value`] for the reading that gives it an empty one.
pub(crate) fn last_option_value(args: &[String], options: &[&str]) -> Option<String> {
    let (_, value) = *option_occurrences(args, options).last()?;
    value.map(str::to_owned)
}

/// The value the last `option` states, read in order the way a server reads its arguments:
/// `option value` takes the next argument whatever it is, `option=value` is one argument, and an
/// `option` with nothing after it states an empty value. `None` when `option` never appears.
/// This is the reading of a server that parses in order, which the prompt cache's slot directory
/// needs; [`last_option_value`] and `model_slots`' reader answer the same question about options
/// that take no such care, and differ at the edges (a missing value, a value that is an option).
pub(crate) fn last_stated_value<'a>(args: &'a [String], option: &str) -> Option<&'a str> {
    let mut stated = None;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if argument == option {
            stated = Some(args.next().map_or("", String::as_str));
        } else if let Some(value) = argument
            .strip_prefix(option)
            .and_then(|rest| rest.strip_prefix('='))
        {
            stated = Some(value);
        }
    }
    stated
}

pub(crate) fn has_option(args: &[String], option: &str) -> bool {
    args.iter().any(|arg| matches_option(arg, option))
}

/// Whether `name` (an argument's option part, without any `=value`) names `option` the way an
/// `argparse` CLI reads it: in full, or as an unambiguous abbreviation (`--gp` for `--gpu`).
/// The adapter's reserved-option match and the fit's reading of a row's placement flag share
/// this one test (rule 11).
pub(crate) fn matches_abbreviation(name: &str, option: &str) -> bool {
    name == option || (name.starts_with("--") && name.len() > 2 && option.starts_with(name))
}

/// [`has_option`] for an `argparse` CLI, which reads an unambiguous abbreviation of a long
/// option as the option itself.
pub(crate) fn names_option_abbreviated(args: &[String], option: &str) -> bool {
    args.iter().any(|argument| {
        let name = argument
            .split_once('=')
            .map_or(argument.as_str(), |pair| pair.0);
        matches_abbreviation(name, option)
    })
}

fn has_any_option(args: &[String], options: &[&str]) -> bool {
    options.iter().any(|option| has_option(args, option))
}

/// The JSON type of a request parameter that becomes a command-line option.
#[derive(Clone, Copy)]
pub(crate) enum ParamKind {
    Float,
    Unsigned,
    Text,
}

/// Appends `flag value` for `params[key]` when it is present, and refuses a value of the wrong
/// JSON type. A number prints without a trailing `.0`.
pub(crate) fn push_param(
    args: &mut Vec<String>,
    params: &Map<String, Value>,
    key: &str,
    flag: &str,
    kind: ParamKind,
) -> Result<(), ParamTypeError> {
    let Some(value) = params.get(key) else {
        return Ok(());
    };
    let text = match kind {
        ParamKind::Float => value.as_f64().map(trim_number).ok_or("numeric"),
        ParamKind::Unsigned => value
            .as_u64()
            .map(|number| number.to_string())
            .ok_or("an unsigned integer"),
        ParamKind::Text => value.as_str().map(str::to_owned).ok_or("a string"),
    }
    .map_err(|expected| ParamTypeError {
        key: key.to_owned(),
        expected,
    })?;
    args.push(flag.to_string());
    args.push(text);
    Ok(())
}

fn trim_number(number: f64) -> String {
    let text = number.to_string();
    text.strip_suffix(".0").unwrap_or(&text).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_flag_carried_by_a_wrapper_is_found_with_its_value_and_the_words_it_takes() {
        let row = args(&[
            "--model-option",
            "du=q8",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--reasoning-effort",
            "--strata-arg",
            "low",
        ]);
        let found = wrapped_occurrences(&row, "--strata-arg", &["--reasoning-effort"]);
        assert_eq!(
            found,
            [WrappedOccurrence {
                start: 6,
                len: 4,
                value: Some("low")
            }]
        );
        // A flag the wrapper does not carry, and the wrapper's own words, are no occurrence.
        assert!(wrapped_occurrences(&row, "--strata-arg", &["--device"]).is_empty());
        assert!(wrapped_occurrences(&row, "--other", &["--reasoning-effort"]).is_empty());
        let bare = args(&["--reasoning-effort", "low"]);
        assert!(wrapped_occurrences(&bare, "--strata-arg", &["--reasoning-effort"]).is_empty());
    }

    #[test]
    fn a_wrapped_flag_with_no_word_behind_it_has_no_value() {
        let last = args(&["--strata-arg", "--reasoning-effort"]);
        let found = wrapped_occurrences(&last, "--strata-arg", &["--reasoning-effort"]);
        assert_eq!((found[0].len, found[0].value), (2, None));
        // The word behind it must travel behind the wrapper too, right after the flag.
        let apart = args(&["--strata-arg", "--reasoning-effort", "low"]);
        assert_eq!(
            wrapped_occurrences(&apart, "--strata-arg", &["--reasoning-effort"])[0].value,
            None
        );
    }

    #[test]
    fn a_wrapped_flag_and_its_value_may_be_inline_and_a_wrapper_takes_the_argument_behind_it() {
        let flag = ["--reasoning-effort"];
        let inline = args(&["--strata-arg=--reasoning-effort", "--strata-arg=low", "--x"]);
        let found = wrapped_occurrences(&inline, "--strata-arg", &flag);
        assert_eq!(
            found,
            [WrappedOccurrence {
                start: 0,
                len: 2,
                value: Some("low")
            }]
        );
        let mixed = args(&[
            "--x",
            "--strata-arg",
            "--reasoning-effort",
            "--strata-arg=low",
        ]);
        let found = wrapped_occurrences(&mixed, "--strata-arg", &flag);
        assert_eq!(
            found,
            [WrappedOccurrence {
                start: 1,
                len: 3,
                value: Some("low")
            }]
        );
        // a wrapper takes whatever stands behind it as its word: the flag after a wrapper that
        // already took one is a word of nobody
        let taken = args(&["--strata-arg", "--strata-arg", "--reasoning-effort"]);
        assert!(wrapped_occurrences(&taken, "--strata-arg", &flag).is_empty());
        // a wrapper at the very end carries no value for the flag before it
        let last = args(&["--strata-arg", "--reasoning-effort", "--strata-arg"]);
        let found = wrapped_occurrences(&last, "--strata-arg", &flag);
        assert_eq!((found[0].len, found[0].value), (2, None));
    }

    fn params(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    #[test]
    fn first_and_last_read_different_occurrences_in_both_spellings() {
        let list = args(&["-c", "8", "--ctx-size=16", "-c", "32"]);
        let names = ["-c", "--ctx-size"];
        assert_eq!(option_value(&list, &names).as_deref(), Some("8"));
        assert_eq!(last_option_value(&list, &names).as_deref(), Some("32"));
        let inline_last = args(&["--ctx-size", "8", "--ctx-size=16"]);
        assert_eq!(option_value(&inline_last, &names).as_deref(), Some("8"));
        assert_eq!(
            last_option_value(&inline_last, &names).as_deref(),
            Some("16")
        );
    }

    #[test]
    fn a_flag_with_nothing_after_it_has_no_value() {
        let names = ["--n"];
        assert_eq!(option_value(&args(&["--n"]), &names), None);
        // The later flag wins for `last` even though it carries no value.
        let list = args(&["--n", "1", "--n"]);
        assert_eq!(option_value(&list, &names).as_deref(), Some("1"));
        assert_eq!(last_option_value(&list, &names), None);
    }

    #[test]
    fn the_token_after_a_flag_is_its_value_even_when_it_looks_like_an_option() {
        let list = args(&["--n", "--n=3"]);
        assert_eq!(option_value(&list, &["--n"]).as_deref(), Some("--n=3"));
        assert_eq!(last_option_value(&list, &["--n"]).as_deref(), Some("3"));
    }

    #[test]
    fn a_longer_option_that_starts_with_the_name_is_not_a_match() {
        let list = args(&["--nn", "1", "--n-x=2", "--nope=3"]);
        assert_eq!(option_value(&list, &["--n"]), None);
        assert_eq!(last_option_value(&list, &["--n"]), None);
    }

    #[test]
    fn filtering_takes_a_flag_with_its_value_but_an_inline_value_alone() {
        let list = args(&["-c", "8", "--keep", "--ctx-size=16", "-n", "1", "-c"]);
        assert_eq!(
            filter_options(&list, &["-c", "--ctx-size"]),
            args(&["--keep", "-n", "1"])
        );
        assert_eq!(filter_options(&list, &[]), list);
    }

    #[test]
    fn push_param_writes_each_kind_and_skips_an_absent_key() {
        let params = params(json!({
            "temperature": 1.0,
            "ratio": 0.55,
            "count": 7,
            "message": "stop now"
        }));
        let mut written = Vec::new();
        for (key, flag, kind) in [
            ("temperature", "--temp", ParamKind::Float),
            ("ratio", "--ratio", ParamKind::Float),
            ("count", "--count", ParamKind::Unsigned),
            ("message", "--message", ParamKind::Text),
            ("absent", "--absent", ParamKind::Text),
        ] {
            push_param(&mut written, &params, key, flag, kind).unwrap();
        }
        assert_eq!(
            written,
            [
                "--temp",
                "1",
                "--ratio",
                "0.55",
                "--count",
                "7",
                "--message",
                "stop now"
            ]
        );
    }

    #[test]
    fn push_param_names_the_key_and_the_expected_type_and_writes_nothing() {
        let params = params(json!({"a": "x", "b": 1.5, "c": -1, "d": 4}));
        for (key, kind, expected) in [
            ("a", ParamKind::Float, "numeric"),
            ("b", ParamKind::Unsigned, "an unsigned integer"),
            ("c", ParamKind::Unsigned, "an unsigned integer"),
            ("d", ParamKind::Text, "a string"),
        ] {
            let mut written = Vec::new();
            let error = push_param(&mut written, &params, key, "--flag", kind).unwrap_err();
            assert_eq!(error.to_string(), format!("`{key}` must be {expected}"));
            assert_eq!(
                error,
                ParamTypeError {
                    key: key.to_owned(),
                    expected
                }
            );
            assert!(written.is_empty(), "{key}");
        }
    }
}
