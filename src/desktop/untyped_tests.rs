//! Which raw arguments of a row no typed field holds: an option the engine's knob table lists is
//! typed, however it is spelled, and every other option is listed with the values it takes.

use super::untyped::untyped_args;
use crate::backend_kind::BackendKind;

fn untyped(kind: BackendKind, raw: &[&str]) -> Vec<String> {
    let raw: Vec<String> = raw.iter().map(ToString::to_string).collect();
    untyped_args(kind.spec(), &raw)
}

#[test]
fn an_option_with_a_typed_field_is_not_listed_whatever_its_spelling() {
    let raw = [
        "-ngl",
        "99",
        "--cache-type-k",
        "q8_0",
        "-c",
        "8192",
        "--temp=0.6",
    ];
    assert!(untyped(BackendKind::LlamaCpp, &raw).is_empty());
}

#[test]
fn an_option_without_one_is_listed_with_its_value_as_written() {
    let raw = [
        "--jinja",
        "-ngl",
        "99",
        "--chat-template-file",
        "qwen.jinja",
        "--seed",
        "-1",
        "--no-warmup",
    ];
    assert_eq!(
        untyped(BackendKind::LlamaCpp, &raw),
        [
            "--jinja",
            "--chat-template-file qwen.jinja",
            "--seed -1",
            "--no-warmup"
        ]
    );
}

#[test]
fn a_flag_written_with_its_value_is_one_option_and_a_positional_word_stands_alone() {
    let raw = [
        "--chat-template=chatml",
        "-ngl",
        "99",
        "stray",
        "--verbose",
        "high",
    ];
    assert_eq!(
        untyped(BackendKind::LlamaCpp, &raw),
        ["--chat-template=chatml", "stray", "--verbose high"]
    );
}

#[test]
fn a_word_between_two_typed_options_is_not_taken_for_the_value_of_an_untyped_one() {
    // `--jinja` takes no value here: the next word belongs to the typed `-ngl`.
    let raw = ["--jinja", "-ngl", "99"];
    assert_eq!(untyped(BackendKind::LlamaCpp, &raw), ["--jinja"]);
}

#[test]
fn no_arguments_list_nothing() {
    assert!(untyped(BackendKind::LlamaCpp, &[]).is_empty());
}
