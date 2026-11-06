//! The option-spelling table `performance_args` folds through.
use super::*;

#[test]
fn every_alias_folds_to_the_one_spelling_the_identity_keeps() {
    for (alias, canonical) in [
        ("-c", "--ctx-size"),
        ("--ctx_size", "--ctx-size"),
        ("--max-context", "--ctx-size"),
        ("--max-seq-len-override", "--ctx-size"),
        ("-b", "--batch-size"),
        ("-ub", "--ubatch-size"),
        ("-t", "--threads"),
        ("-tb", "--threads-batch"),
        ("-ctk", "--cache-type-k"),
        ("-ctv", "--cache-type-v"),
        ("-np", "--parallel"),
        ("-m", "--model"),
        ("-mm", "--mmproj"),
        ("-ngl", "--gpu-layers"),
        ("--n-gpu-layers", "--gpu-layers"),
        ("-fa", "--flash-attn"),
        ("--spec-type", "--spec"),
    ] {
        assert_eq!(canonical_option(alias), canonical, "{alias}");
        assert_eq!(canonical_option(canonical), canonical, "{canonical} stays");
    }
}

#[test]
fn an_option_without_an_alias_is_kept_as_written() {
    for name in ["--ctx-size", "--unknown", "positional", "-x"] {
        assert_eq!(canonical_option(name), name);
    }
}

#[test]
fn aliases_make_one_identity_and_ignored_options_make_none() {
    let spelled =
        |list: &[&str]| performance_args(&list.iter().map(ToString::to_string).collect::<Vec<_>>());
    assert_eq!(spelled(&["-c", "8192"]), spelled(&["--max-context=8192"]));
    assert_eq!(spelled(&["--temp", "0.7", "--jinja"]), spelled(&[]));
}
