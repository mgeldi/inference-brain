//! The `llama-server` options upstream removed, and what the llama.cpp adapter does with a row, a
//! preset or a request that still states one. A removed option is an invalid argument to the
//! server, which then stops before it serves; caught here, the start is refused before the model
//! that serves is stopped, in the product's words, or the option is left out where that changes
//! nothing.
//!
//! - **Refused** ([`refusal`]): the load options `--mlock`, `--no-mmap`, `--mmap` and `--direct-io`.
//!   No build the product installs or has qualified has them (`common/arg.cpp` of `b11574`,
//!   `b11960` and `b12359`); `--load-mode` took their place, and the refusal names its value.
//! - **Left out** ([`without_dropped`]): `--defrag-thold` (`-dt`) and its value. `b11960` read it
//!   and did nothing but warn that it is deprecated; `b12359` refuses it. Leaving it out keeps a
//!   row that ran on the old build running on both.
//!
//! Start at [`refusal`].

use crate::launch::argv::{matches_option, split_options};
use crate::launch::knobs::PrecedenceNote;
use crate::launch::{ArgSource, LaunchError};

/// Each removed load option and the `--load-mode` that means what it meant: memory-mapping was
/// the default, so `--mlock` locked a mapped model.
const REFUSED: [(&str, &str); 4] = [
    ("--no-mmap", "--load-mode none"),
    ("--mmap", "--load-mode mmap"),
    ("--mlock", "--load-mode mmap+mlock"),
    ("--direct-io", "--load-mode dio"),
];

/// The removed options that did nothing in the last build that read them, each with its value.
const DROPPED: [&str; 2] = ["--defrag-thold", "-dt"];

/// The refusal of the first removed load option the `sources` state, each with the source it is
/// read as; `None` when they state none.
pub(crate) fn refusal(sources: &[(ArgSource, &[String])]) -> Option<LaunchError> {
    sources.iter().find_map(|(origin, args)| {
        args.iter().find_map(|arg| {
            REFUSED
                .iter()
                .find(|(name, _)| matches_option(arg, name))
                .map(|(name, instead)| LaunchError::RemovedOption {
                    origin: *origin,
                    family: "llama.cpp",
                    name: (*name).to_owned(),
                    instead,
                })
        })
    })
}

/// `args` without the options that are left out, and a note for each one taken, as `source`.
pub(crate) fn without_dropped(
    source: ArgSource,
    args: &[String],
) -> (Vec<String>, Vec<PrecedenceNote>) {
    let split = split_options(args, &DROPPED);
    let notes = split
        .removed
        .into_iter()
        .map(|option| PrecedenceNote::RemovedOptionDropped { source, option })
        .collect();
    (split.kept, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn a_removed_load_option_is_refused_with_the_load_mode_that_replaces_it() {
        for (option, instead) in REFUSED {
            let row = args(&["--jinja", option]);
            let refused = refusal(&[(ArgSource::Model, &row)]).expect("refused");
            assert_eq!(
                refused.to_string(),
                format!(
                    "model option `{option}` was removed from llama.cpp: use `{instead}` instead"
                )
            );
        }
    }

    #[test]
    fn the_refusal_names_the_source_that_states_the_option() {
        let row = args(&["-ngl", "99"]);
        let preset = args(&["--mlock"]);
        let refused = refusal(&[(ArgSource::Model, &row), (ArgSource::Preset, &preset)]);
        assert!(matches!(
            refused,
            Some(LaunchError::RemovedOption {
                origin: ArgSource::Preset,
                ..
            })
        ));
        // `--load-mode` and the options that merely start alike are no removed option.
        let current = args(&["--load-mode", "mmap+mlock", "--mmproj", "a.gguf"]);
        assert!(refusal(&[(ArgSource::Model, &current)]).is_none());
    }

    #[test]
    fn the_defragmentation_threshold_is_left_out_with_its_value_and_noted() {
        let row = args(&["-ngl", "99", "--defrag-thold", "0.1", "-dt=0.2", "--jinja"]);
        let (kept, notes) = without_dropped(ArgSource::Model, &row);
        assert_eq!(kept, args(&["-ngl", "99", "--jinja"]));
        assert_eq!(
            notes,
            vec![
                PrecedenceNote::RemovedOptionDropped {
                    source: ArgSource::Model,
                    option: "--defrag-thold".into()
                },
                PrecedenceNote::RemovedOptionDropped {
                    source: ArgSource::Model,
                    option: "-dt".into()
                },
            ]
        );
        assert!(refusal(&[(ArgSource::Model, &row)]).is_none());
    }
}
