//! Whether a GGUF file is a model file at all: not empty, opened by the GGUF magic, a
//! header and tensor-info table the bounded reader (`gguf::read`) can walk, and tensor data that
//! lies inside the file. The check reads the header and the tensor infos and never the tensor data,
//! so a file of any size costs the few megabytes of its table.
//!
//! Start at [`fault_of`]. `None` is "nothing found wrong", which is all a check of the header can
//! say: a file whose tensor sizes have no figure is not judged on its bounds. One file is judged;
//! the shards of a split model are each a file of their own, and the caller asks of every one.

use super::gguf::{self, GgufError, Want};
use std::path::Path;

/// What is wrong with a file that should be a GGUF model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum FileFault {
    /// The file holds no byte.
    #[error("the file is empty")]
    Empty,
    /// The file does not start with the GGUF magic: another kind of file named like a model.
    #[error("the file is not a GGUF model file")]
    NotGguf,
    /// A valid GGUF adapter contains weight deltas and needs its base model.
    #[error("the GGUF file contains an adapter; choose its full base model to register weights")]
    AdapterOnly,
    /// The header or the tensor table cannot be read: a damaged file, or one cut off before its
    /// table ends.
    #[error("the GGUF header of the file cannot be read")]
    Unreadable,
    /// The tensor table names data beyond the end of the file: the file was cut off.
    #[error("the file is incomplete: its tensor data reaches beyond the end of the file")]
    Truncated,
}

impl FileFault {
    /// The fault as one stable word, for a window that says it in its own language.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::NotGguf => "not_gguf",
            Self::AdapterOnly => "adapter_only",
            Self::Unreadable => "unreadable",
            Self::Truncated => "truncated",
        }
    }
}

/// What is wrong with the GGUF file at `path`, or `None` when its header, its tensor table and
/// the bounds of its tensor data hold. A file that cannot be opened or measured is not judged: its
/// absence is the caller's question, and a file that is not there is no damaged file.
pub(crate) fn fault_of(path: &Path) -> Option<FileFault> {
    let length = std::fs::metadata(path).ok()?.len();
    if length == 0 {
        return Some(FileFault::Empty);
    }
    match gguf::read(path, Want::TensorNames) {
        Ok(facts) if facts.adapter_only => Some(FileFault::AdapterOnly),
        Ok(facts) => facts
            .data_end
            .is_some_and(|end| end > length)
            .then_some(FileFault::Truncated),
        Err(GgufError::NotGguf) => Some(FileFault::NotGguf),
        Err(GgufError::Open { .. } | GgufError::Read(_)) => None,
        Err(_) => Some(FileFault::Unreadable),
    }
}
