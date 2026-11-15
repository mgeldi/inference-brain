//! What a model file's chat template says of the model — whether it thinks, whether it reads
//! images — read from the file at a path.
//!
//! `thinks_in_file` and `reads_images_in_file` are the whole read: a name that is a GGUF is parsed
//! for its key/value table and no further (the tensor tables and the weights are never opened),
//! and the answer is [`crate::model_file::gguf::GgufFacts::thinks`] (or `reads_images`) of what was
//! read — `Some(true)` for a template that speaks of thinking (or names an image part),
//! `Some(false)` for a template that was read and speaks of none.
//!
//! Every other answer is `None`: **unknown**, never "does not think". A name that is not a GGUF, a
//! file that cannot be opened, a file that states no template, a template that is not text and one
//! longer than the reader's bound each say nothing, so a caller adds nothing to a row it cannot
//! read. The one rule of the template is the reader's; this module is the door for a caller holding
//! a path, as `quant::of_file` is for the quantisation the same header states.

use super::gguf::{self, GgufFacts, Want};
use std::path::Path;

/// Whether the chat template of the GGUF at `path` asks the model to think: `None` when the file
/// cannot be read, is no GGUF, states no template, or states one the reader will not keep.
pub(crate) fn thinks_in_file(path: &Path) -> Option<bool> {
    metadata_of(path).and_then(|facts| facts.thinks())
}

/// Whether the chat template of the GGUF at `path` names an image part, which is the file's own
/// word that the model reads images: `None` for every file [`thinks_in_file`] says nothing of.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the model summary's vision offer reads it")
)]
pub(crate) fn reads_images_in_file(path: &Path) -> Option<bool> {
    metadata_of(path).and_then(|facts| facts.reads_images())
}

/// The key/value table of the GGUF at `path`: `None` for a name that is no GGUF and for a file
/// that cannot be read.
fn metadata_of(path: &Path) -> Option<GgufFacts> {
    if !gguf::named_gguf(path) {
        return None;
    }
    gguf::read(path, Want::Metadata).ok()
}
