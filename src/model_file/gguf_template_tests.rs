//! Whether a model file's chat template says the model thinks: the two words the rule looks for,
//! a template that states neither, a file that states no template at all, a template of a shape the
//! reader does not know, one that is not text, and the bound past which the reader says nothing.
//! Synthetic documents from `testkit::gguf`; no real file is opened.

use super::gguf::{MAX_TEMPLATE_BYTES, Want, read_counted, read_from};
use crate::testkit::gguf::{ARRAY, STRING, UINT64};
use crate::testkit::{Gguf, TempDir};
use std::io::BufReader;

/// A template of exactly `filler` bytes that ends in `tail`, so that a test states a length and the
/// words the rule looks for separately.
fn template_of(filler: usize, tail: &str) -> String {
    let mut text = String::with_capacity(filler + tail.len());
    text.push_str("<|im_start|>user\n");
    while text.len() < filler {
        text.push(' ');
    }
    text.push_str(tail);
    text
}

/// A document: an architecture, the chat template `text`, and a key after it that a reader must
/// still reach.
fn with_template(text: &str) -> Gguf {
    Gguf::new()
        .string("general.architecture", "widget")
        .string("tokenizer.chat_template", text)
        .number("widget.block_count", 32)
}

/// The answer of the rule for `document`, reading the metadata and no further.
fn thinks(document: &Gguf) -> Option<bool> {
    read_from(
        &mut BufReader::new(document.bytes().as_slice()),
        Want::Metadata,
    )
    .expect("the fixture parses")
    .thinks()
}

#[test]
fn a_template_with_a_think_block_says_the_model_thinks() {
    let document = with_template("<|im_start|>user\n<|im_start|>assistant\n<think>\n");
    assert_eq!(thinks(&document), Some(true));
}

#[test]
fn a_template_with_the_thinking_flag_says_the_model_thinks() {
    let document = with_template(
        "{% if enable_thinking %}You may reason first.{% endif %}\n<|im_start|>assistant\n",
    );
    assert_eq!(thinks(&document), Some(true));
}

/// WIN-276: gpt-oss's harmony template has no `<think>`; it reasons in the analysis channel and a
/// request sets its level. Either says the model thinks.
#[test]
fn a_harmony_template_says_the_model_thinks() {
    let channel = with_template(
        "{%- if message.thinking %}{{- '<|start|>assistant<|channel|>analysis<|message|>' + message.thinking + '<|end|>' }}{%- endif %}",
    );
    assert_eq!(thinks(&channel), Some(true));
    let level = with_template(
        "{%- if reasoning_effort is defined %}{{- 'Reasoning: ' + reasoning_effort }}{%- endif %}",
    );
    assert_eq!(thinks(&level), Some(true));
}

#[test]
fn a_template_that_states_neither_word_says_the_model_does_not_think() {
    let document =
        with_template("<|im_start|>user\n{{ messages }}\n<|im_start|>assistant\n{{ 'Answer:' }}\n");
    assert_eq!(thinks(&document), Some(false));
}

#[test]
fn a_file_that_states_no_template_is_unknown() {
    let document = Gguf::new()
        .string("general.architecture", "widget")
        .number("widget.block_count", 32);
    assert_eq!(
        thinks(&document),
        None,
        "no template read is not \"does not think\""
    );
}

#[test]
fn a_template_of_another_shape_is_unknown_and_the_file_is_read_on() {
    let document = Gguf::new()
        .string("general.architecture", "widget")
        .entry(
            "tokenizer.chat_template",
            ARRAY,
            [
                UINT64.to_le_bytes().to_vec(),
                1_u64.to_le_bytes().to_vec(),
                7_u64.to_le_bytes().to_vec(),
            ]
            .concat(),
        )
        .number("widget.block_count", 32);

    let facts = read_from(
        &mut BufReader::new(document.bytes().as_slice()),
        Want::Metadata,
    )
    .expect("a template of an unknown shape does not refuse the file");

    assert_eq!(facts.thinks(), None);
    assert_eq!(
        facts.block_count,
        Some(32),
        "the key behind the template is reached: its bytes were stepped over"
    );
}

#[test]
fn a_template_that_is_not_text_is_unknown_and_the_file_is_read_on() {
    // The length the file states, then bytes that are not utf-8: the reader walked them already,
    // so the answer is unknown and not an error.
    let bytes: Vec<u8> = vec![0xff, 0xfe, b'<', b't', b'h', b'i', b'n', b'k', b'>'];
    let document = Gguf::new()
        .string("general.architecture", "widget")
        .entry(
            "tokenizer.chat_template",
            STRING,
            [
                u64::try_from(bytes.len())
                    .expect("a short value")
                    .to_le_bytes()
                    .to_vec(),
                bytes,
            ]
            .concat(),
        )
        .number("widget.block_count", 32);

    let facts = read_from(
        &mut BufReader::new(document.bytes().as_slice()),
        Want::Metadata,
    )
    .expect("a template that is not utf-8 does not refuse the file");

    assert_eq!(facts.thinks(), None);
    assert_eq!(facts.block_count, Some(32));
}

#[test]
fn a_template_over_the_bound_is_unknown_and_its_bytes_are_stepped_over() {
    let over = template_of(
        usize::try_from(MAX_TEMPLATE_BYTES).expect("a small bound") + 8 * 1024,
        "<think>",
    );
    let document = with_template(&over);

    let facts = read_from(
        &mut BufReader::new(document.bytes().as_slice()),
        Want::Metadata,
    )
    .expect("a long template does not refuse the file");

    assert_eq!(
        facts.thinks(),
        None,
        "over the bound the reader says nothing"
    );
    assert_eq!(
        facts.block_count,
        Some(32),
        "the key behind a template it refused to keep is reached"
    );
}

#[test]
fn a_template_at_the_bound_is_read() {
    // The bound is "larger than": a template of exactly the bound is one the reader keeps.
    let at = template_of(
        usize::try_from(MAX_TEMPLATE_BYTES).expect("a small bound") - "<think>".len(),
        "<think>",
    );
    assert_eq!(
        at.len(),
        usize::try_from(MAX_TEMPLATE_BYTES).expect("a small bound")
    );

    assert_eq!(thinks(&with_template(&at)), Some(true));
}

#[test]
fn a_long_template_costs_its_own_bytes_and_nothing_behind_the_tables() {
    let over = template_of(
        usize::try_from(MAX_TEMPLATE_BYTES).expect("a small bound") + 8 * 1024,
        "enable_thinking",
    );
    let document = with_template(&over);
    let dir = TempDir::new("gguf-template-bound");
    let path = dir.write("model.gguf", document.bytes());
    let bound = u64::try_from(document.metadata_end()).expect("a small fixture");

    let (_, pulled) = read_counted(&path, Want::Metadata).expect("the metadata reads");

    assert!(
        pulled <= bound,
        "a metadata read pulled {pulled} bytes for a key/value table that ends at {bound}"
    );
}
