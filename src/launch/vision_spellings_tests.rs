//! The spellings that a row of an engine whose reader is named in its launch template (Edge0's
//! `args`) can carry the images word in, and what each of them says: the one table every reader of
//! "the row states images" is held to. `states_images` and `argv::wrapped_flags` are checked here;
//! the product's edit of a row (`product::vision_wrapped_tests`) and the launcher's reader template
//! with the adapter (`launcher::reader_template::tests`) walk the same table over their own
//! readings, so the launch, the launcher, the switch and the window can never read one row two ways.

use super::argv::{wrapped_flags, wrapped_occurrences, wrapper_words};
use super::vision::states_images;
use crate::backend_kind::edge0::EDGE0_READER;

/// One way an Edge0 row's `args` can carry, or fail to carry, the images word.
pub(crate) struct Spelling {
    pub(crate) name: &'static str,
    pub(crate) args: &'static [&'static str],
    /// Whether the arguments state images.
    pub(crate) stated: bool,
}

pub(crate) const SPELLINGS: &[Spelling] = &[
    Spelling {
        name: "no arguments",
        args: &[],
        stated: false,
    },
    Spelling {
        name: "the pair",
        args: &["--strata-arg", "--vision"],
        stated: true,
    },
    Spelling {
        name: "the flag spelled inline",
        args: &["--strata-arg=--vision"],
        stated: true,
    },
    Spelling {
        name: "the pair behind other words of the wrapper",
        args: &[
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--vision",
        ],
        stated: true,
    },
    Spelling {
        name: "the pair between model options",
        args: &[
            "--model-option",
            "du=q8",
            "--strata-arg",
            "--vision",
            "--model-option",
            "ple-io=direct",
        ],
        stated: true,
    },
    Spelling {
        name: "the wrapper and the flag split by another argument",
        args: &["--strata-arg", "--model-option", "du=q8", "--vision"],
        stated: false,
    },
    Spelling {
        name: "the pair twice",
        args: &["--strata-arg", "--vision", "--strata-arg", "--vision"],
        stated: true,
    },
    Spelling {
        name: "both spellings",
        args: &["--strata-arg", "--vision", "--strata-arg=--vision"],
        stated: true,
    },
    Spelling {
        name: "a bare flag",
        args: &["--vision"],
        stated: false,
    },
    Spelling {
        name: "a wrapper whose word is the wrapper",
        args: &["--strata-arg", "--strata-arg", "--vision"],
        stated: false,
    },
    Spelling {
        name: "the inline wrapper whose word is the wrapper",
        args: &["--strata-arg=--strata-arg", "--vision"],
        stated: false,
    },
    Spelling {
        name: "a wrapper whose word is the wrapper, then the pair",
        args: &["--strata-arg", "--strata-arg", "--strata-arg", "--vision"],
        stated: true,
    },
    Spelling {
        name: "the wrapper last",
        args: &["--vision", "--strata-arg"],
        stated: false,
    },
    Spelling {
        name: "the flag in another case",
        args: &["--strata-arg", "--VISION"],
        stated: false,
    },
    Spelling {
        name: "another word that starts like the flag",
        args: &["--strata-arg", "--vision-tokens", "--strata-arg", "12"],
        stated: false,
    },
];

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn the_launch_reads_every_spelling_as_the_table_says() {
    for spelling in SPELLINGS {
        let args = words(spelling.args);
        assert_eq!(
            states_images(&EDGE0_READER, &args),
            spelling.stated,
            "{}",
            spelling.name
        );
        let carried = wrapped_flags(&args, EDGE0_READER.wrapper, &[EDGE0_READER.flag]);
        assert_eq!(!carried.is_empty(), spelling.stated, "{}", spelling.name);
        // the reader that also takes a flag's value finds the flag in the same places
        let valued = wrapped_occurrences(&args, EDGE0_READER.wrapper, &[EDGE0_READER.flag]);
        assert_eq!(!valued.is_empty(), spelling.stated, "{}", spelling.name);
    }
}

#[test]
fn the_wrapper_takes_the_argument_behind_it_or_one_inline_word() {
    let args = words(&[
        "--strata-arg",
        "--strata-arg",
        "--x",
        "--strata-arg=--y",
        "--strata-arg",
    ]);
    let found: Vec<_> = wrapper_words(&args, "--strata-arg")
        .into_iter()
        .map(|word| (word.start, word.len, word.word))
        .collect();
    assert_eq!(
        found,
        [
            (0, 2, Some("--strata-arg")),
            (3, 1, Some("--y")),
            (4, 1, None)
        ]
    );
}
