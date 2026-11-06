//! Whether a model file's chat template asks the model to think, read from the file at a path.
//!
//! `thinks_in_file` is the whole read: a name that is a GGUF is parsed for its key/value table and
//! no further (the tensor tables and the weights are never opened), and the answer is
//! [`crate::model_file::gguf::GgufFacts::thinks`] of what was read — `Some(true)` for a template
//! that speaks of thinking, `Some(false)` for a template that was read and speaks of none.
//!
//! Every other answer is `None`: **unknown**, never "does not think". A name that is not a GGUF, a
//! file that cannot be opened, a file that states no template, a template that is not text and one
//! longer than the reader's bound each say nothing, so a caller adds nothing to a row it cannot
//! read. The one rule of the template is the reader's; this module is the door for a caller holding
//! a path, as `quant::of_file` is for the quantisation the same header states.

use super::gguf::{self, Want};
use std::path::Path;

/// Whether the chat template of the GGUF at `path` asks the model to think: `None` when the file
/// cannot be read, is no GGUF, states no template, or states one the reader will not keep.
pub(crate) fn thinks_in_file(path: &Path) -> Option<bool> {
    if !gguf::named_gguf(path) {
        return None;
    }
    gguf::read(path, Want::Metadata)
        .ok()
        .and_then(|facts| facts.thinks())
}
