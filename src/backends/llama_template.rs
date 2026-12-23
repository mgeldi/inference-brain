//! The chat template llama.cpp is given for a model file that ships an unusable one.
//!
//! Some community editions of Mistral 5 Nano carry a text-only stand-in for the publisher's chat
//! template: no thinking marks, so the thoughts run into the answer, and neither tools nor images.
//! Such a file is started with the template llama.cpp ships for the model
//! (`models/templates/mistralai-NemoChonk.jinja` at b13465, MIT). A template the row or the request
//! names wins, and a file that speaks of thinking keeps its own. Start at [`stand_in`].

use crate::launch::argv::last_option_value;
use crate::model_file::gguf::{self, Want};
use std::path::Path;

const TEMPLATE: &str = include_str!("templates/mistralai-NemoChonk.jinja");
const FLAGS: &[&str] = &["--chat-template", "--chat-template-file"];

/// The option that replaces the template of `file`, nothing when its own serves or `sources` name one.
pub(super) fn stand_in(file: &Path, sources: [&[String]; 2]) -> Option<[String; 2]> {
    let chosen = (sources.iter()).any(|args| last_option_value(args, FLAGS).is_some());
    if chosen || !named_like_one(file) {
        return None;
    }
    let facts = gguf::read(file, Want::Metadata).ok()?;
    (facts.lacks_mistral5_template()).then(|| ["--chat-template".to_owned(), TEMPLATE.to_owned()])
}

/// Whether the name says Mistral 5: only then is the header read, since commands are built often.
fn named_like_one(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_ascii_lowercase();
    name.contains("nemochonk") || name.contains("mistral-5")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{Gguf, TempDir};

    fn asked(name: &str, architecture: &str, template: &str, args: &[&str]) -> bool {
        let temp = TempDir::new("mistral-template");
        let file = temp.join(name);
        let document = Gguf::new()
            .string("general.architecture", architecture)
            .string("tokenizer.chat_template", template);
        std::fs::write(&file, document.bytes()).unwrap();
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        stand_in(&file, [&args, &[]]).is_some()
    }

    #[test]
    fn only_a_mistral_5_file_without_thinking_marks_gets_the_template() {
        let name = "NemoChonk-Nano-Uncensored-IQ2_M.gguf";
        assert!(asked(name, "nemochonk", "[INST]", &[]));
        assert!(!asked(name, "nemochonk", TEMPLATE, &[]));
        assert!(!asked(name, "llama", "[INST]", &[]));
        assert!(!asked("other.gguf", "nemochonk", "[INST]", &[]));
        for flag in FLAGS {
            assert!(!asked(name, "nemochonk", "[INST]", &[flag, "mine"]));
        }
    }
}
