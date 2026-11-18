//! The refusal declaration: which kinds have a line, and what is read of it. The lines are the ones
//! Basalt 0.4.1 printed on an RTX 5090 (32 GB) with the 27B pack, `--kv int8` and `--vision dynamic`
//! when the start did not fit (exit 1 each time; two more starts, with `--vram-reserve-mib 2048`
//! and with `--vision off`, printed the second line again).

use super::BackendKind;
use super::refusal::{MAX_REASON_CHARS, refusal_reason};

/// The engine's refusals as measured: the line, and the reason a person is shown.
const MEASURED: [(&str, &str); 2] = [
    (
        "[server] error: qwen35: 4 session(s) of 65536 cells need 11931 MiB, 13677 MiB are free; lower --max-context or --parallel",
        "qwen35: 4 session(s) of 65536 cells need 11931 MiB, 13677 MiB are free; lower --max-context or --parallel",
    ),
    (
        "[server] error: qwen35: 2 session(s) of 131072 cells need 11182 MiB, 13679 MiB are free; lower --max-context or --parallel",
        "qwen35: 2 session(s) of 131072 cells need 11182 MiB, 13679 MiB are free; lower --max-context or --parallel",
    ),
];

#[test]
fn basalt_is_the_kind_that_declares_a_refusal_line_and_it_is_the_servers_error_line() {
    let declared: Vec<&str> = BackendKind::ALL
        .into_iter()
        .filter(|kind| kind.refusal_prefix().is_some())
        .map(BackendKind::as_str)
        .collect();
    assert_eq!(declared, ["basalt"]);
    assert_eq!(
        BackendKind::Basalt.refusal_prefix(),
        Some("[server] error:")
    );
}

#[test]
fn the_measured_refusals_give_the_text_behind_the_prefix_as_the_reason() {
    let prefix = BackendKind::Basalt
        .refusal_prefix()
        .expect("Basalt's prefix");
    for (line, reason) in MEASURED {
        assert_eq!(
            refusal_reason(prefix, line).as_deref(),
            Some(reason),
            "{line}"
        );
    }
}

#[test]
fn only_a_line_that_starts_with_the_prefix_is_a_refusal() {
    let prefix = "[server] error:";
    for line in [
        "[server] ready http://127.0.0.1:18123/v1 openai+anthropic",
        "[server] loading cuda0 18.4 / 18.4 GiB",
        "the engine said [server] error: not at the start",
        "[server] error",
        "[server] error:",
        "[server] error:    ",
        "",
    ] {
        assert_eq!(refusal_reason(prefix, line), None, "{line:?}");
    }
    // Blanks in front of the prefix do not hide it.
    assert_eq!(
        refusal_reason(prefix, "  [server] error: no card").as_deref(),
        Some("no card")
    );
}

#[test]
fn a_reason_is_one_clean_line_of_bounded_length() {
    let prefix = "[server] error:";
    assert_eq!(
        refusal_reason(prefix, "[server] error: a\tb\u{1b}[31mc\r").as_deref(),
        Some("a b [31mc")
    );
    let long = format!("[server] error: {}", "x".repeat(MAX_REASON_CHARS * 3));
    let reason = refusal_reason(prefix, &long).expect("a reason");
    assert_eq!(reason.chars().count(), MAX_REASON_CHARS);
}
