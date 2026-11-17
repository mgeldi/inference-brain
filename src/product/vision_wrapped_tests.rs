//! The images word behind a wrapper option (`product::vision_wrapped`), over a table of the shapes an
//! Edge0 row's `args` come in: the pair the switch writes, other words behind the same wrapper, the
//! inline spelling, a bare flag that is nobody's word, a wrapper with nothing behind it, and the
//! flag twice. Plain functions over lists of words; no file, no catalog.

use super::vision_wrapped::{states, with_flag, without_flag};
use crate::backend_kind::edge0::EDGE0_READER;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

/// A row's `args` and what they say, the pair added by "on", and the pair taken out by "off".
struct Shape {
    name: &'static str,
    args: &'static [&'static str],
    stated: bool,
    on: &'static [&'static str],
    off: &'static [&'static str],
}

const PAIR: [&str; 2] = ["--strata-arg", "--vision"];

const SHAPES: &[Shape] = &[
    Shape {
        name: "no arguments",
        args: &[],
        stated: false,
        on: &PAIR,
        off: &[],
    },
    Shape {
        name: "the shipped row",
        args: &[
            "--model-option",
            "du=q8",
            "--model-option",
            "ple-io=direct",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
        ],
        stated: false,
        on: &[
            "--model-option",
            "du=q8",
            "--model-option",
            "ple-io=direct",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--vision",
        ],
        off: &[
            "--model-option",
            "du=q8",
            "--model-option",
            "ple-io=direct",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
        ],
    },
    Shape {
        name: "the pair in the middle of other words behind the wrapper",
        args: &[
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--vision",
            "--strata-arg",
            "--reasoning-effort",
            "--strata-arg",
            "low",
        ],
        stated: true,
        on: &[
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--vision",
            "--strata-arg",
            "--reasoning-effort",
            "--strata-arg",
            "low",
        ],
        off: &[
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--reasoning-effort",
            "--strata-arg",
            "low",
        ],
    },
    Shape {
        name: "the flag spelled inline",
        args: &["--model-option", "du=q4", "--strata-arg=--vision"],
        stated: true,
        on: &["--model-option", "du=q4", "--strata-arg=--vision"],
        off: &["--model-option", "du=q4"],
    },
    Shape {
        name: "the flag twice, in both spellings",
        args: &["--strata-arg", "--vision", "--strata-arg=--vision", "--x"],
        stated: true,
        on: &["--strata-arg", "--vision", "--strata-arg=--vision", "--x"],
        off: &["--x"],
    },
    Shape {
        name: "a bare flag is nobody's word",
        args: &["--vision", "--model-option", "du=q8"],
        stated: false,
        on: &[
            "--vision",
            "--model-option",
            "du=q8",
            "--strata-arg",
            "--vision",
        ],
        off: &["--vision", "--model-option", "du=q8"],
    },
    Shape {
        name: "the flag as the value of another option",
        args: &["--model-option", "--vision"],
        stated: false,
        on: &["--model-option", "--vision", "--strata-arg", "--vision"],
        off: &["--model-option", "--vision"],
    },
    Shape {
        name: "a wrapper with nothing behind it",
        args: &["--model-option", "du=q8", "--strata-arg"],
        stated: false,
        on: &["--model-option", "du=q8", "--strata-arg", "--vision"],
        off: &["--model-option", "du=q8", "--strata-arg"],
    },
    Shape {
        name: "another word that starts like the flag",
        args: &["--strata-arg", "--vision-tokens", "--strata-arg", "12"],
        stated: false,
        on: &[
            "--strata-arg",
            "--vision-tokens",
            "--strata-arg",
            "12",
            "--strata-arg",
            "--vision",
        ],
        off: &["--strata-arg", "--vision-tokens", "--strata-arg", "12"],
    },
];

#[test]
fn every_shape_says_what_it_says_and_goes_on_and_off_without_moving_another_word() {
    for shape in SHAPES {
        let args = words(shape.args);
        assert_eq!(states(&args, &EDGE0_READER), shape.stated, "{}", shape.name);
        assert_eq!(
            with_flag(args.clone(), &EDGE0_READER),
            words(shape.on),
            "{}: on",
            shape.name
        );
        assert_eq!(
            without_flag(args, &EDGE0_READER),
            words(shape.off),
            "{}: off",
            shape.name
        );
    }
}

#[test]
fn on_and_off_are_idempotent_and_the_flag_is_never_doubled() {
    for shape in SHAPES {
        let on = with_flag(words(shape.args), &EDGE0_READER);
        assert!(states(&on, &EDGE0_READER), "{}", shape.name);
        assert_eq!(
            with_flag(on.clone(), &EDGE0_READER),
            on,
            "{}: on twice",
            shape.name
        );
        let off = without_flag(on, &EDGE0_READER);
        assert!(!states(&off, &EDGE0_READER), "{}", shape.name);
        assert_eq!(
            without_flag(off.clone(), &EDGE0_READER),
            off,
            "{}: off twice",
            shape.name
        );
    }
}
