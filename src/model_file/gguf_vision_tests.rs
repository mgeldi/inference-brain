//! Whether a model file's chat template names an image part, which is the file's own word that
//! the model reads images: the templates of the families that do (Qwen-VL, Gemma, Mistral, LLaVA,
//! the OpenAI part), one that is text only, a file with no template, and the door for a path.
//! Synthetic documents from `testkit::gguf`; no real file is opened.

use super::chat_template::reads_images_in_file;
use super::gguf::{Want, read_from};
use crate::testkit::{Gguf, TempDir};
use std::io::BufReader;

/// A document that states the chat template `text`.
fn with_template(text: &str) -> Gguf {
    Gguf::new()
        .string("general.architecture", "widget")
        .string("tokenizer.chat_template", text)
        .number("widget.block_count", 32)
}

/// The answer of the rule for a file whose template is `text`.
fn reads(text: &str) -> Option<bool> {
    read_from(
        &mut BufReader::new(with_template(text).bytes().as_slice()),
        Want::Metadata,
    )
    .expect("the fixture parses")
    .reads_images()
}

#[test]
fn a_qwen_vl_template_reads_images() {
    assert_eq!(
        reads(
            "{%- if item.type == 'image' %}<|vision_start|><|image_pad|><|vision_end|>{%- endif %}"
        ),
        Some(true)
    );
    assert_eq!(
        reads("{{- '<|vision_start|>' }}"),
        Some(true),
        "the token alone is enough"
    );
}

#[test]
fn a_gemma_template_reads_images() {
    assert_eq!(
        reads("{%- if part['type'] == 'image' -%}{{ '<start_of_image>' }}{%- endif -%}"),
        Some(true)
    );
    assert_eq!(reads("{{ '\\n\\n<start_of_image>\\n\\n' }}"), Some(true));
}

#[test]
fn a_mistral_template_reads_images() {
    assert_eq!(
        reads("{%- elif chunk['type'] == 'image' %}{{- '[IMG]' }}"),
        Some(true)
    );
    assert_eq!(reads("{{- '[IMG]' }}"), Some(true), "the token alone");
}

#[test]
fn the_other_spellings_of_an_image_part_read_images() {
    for template in [
        r#"{% if content.type == "image" %}x{% endif %}"#,
        "{% if content.type == 'image_url' %}x{% endif %}",
        "{{ '<image>\\n' }}{{ message.content }}",
        "{{ '<|image|>' }}",
    ] {
        assert_eq!(reads(template), Some(true), "{template}");
    }
}

#[test]
fn a_text_only_template_is_read_and_reads_no_images() {
    assert_eq!(
        reads("<|im_start|>user\n{{ message.content }}<|im_end|>\n<|im_start|>assistant\n"),
        Some(false)
    );
    assert_eq!(
        reads("You describe what an image of a cat shows.\n{{ messages }}"),
        Some(false),
        "the word in prose is no image part"
    );
}

#[test]
fn a_file_with_no_template_is_unknown() {
    let document = Gguf::new()
        .string("general.architecture", "widget")
        .number("widget.block_count", 32);
    let facts = read_from(
        &mut BufReader::new(document.bytes().as_slice()),
        Want::Metadata,
    )
    .expect("the fixture parses");
    assert_eq!(
        facts.reads_images(),
        None,
        "no template read is not \"cannot read images\""
    );
}

#[test]
fn the_door_for_a_path_reads_the_file_and_says_nothing_of_anything_else() {
    let dir = TempDir::new("gguf-vision-door");
    let seeing = dir.write(
        "seeing.gguf",
        with_template("{{ '<start_of_image>' }}").bytes(),
    );
    let text = dir.write("text.gguf", with_template("{{ message.content }}").bytes());
    let renamed = dir.write(
        "seeing.bin",
        with_template("{{ '<start_of_image>' }}").bytes(),
    );

    assert_eq!(reads_images_in_file(&seeing), Some(true));
    assert_eq!(reads_images_in_file(&text), Some(false));
    assert_eq!(
        reads_images_in_file(&renamed),
        None,
        "a name that is no GGUF is not read"
    );
    assert_eq!(
        reads_images_in_file(&dir.join("missing.gguf")),
        None,
        "a file that is not there says nothing"
    );
}
