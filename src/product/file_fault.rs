//! Whether the model file of a card is a whole GGUF, asked of every shard of a split
//! model, and remembered per version of each file so that the catalog summary a window polls reads
//! a table once per change of the file and not once per poll.
//!
//! Start at [`artifact_fault`]. Only a file **named** like a GGUF is judged (`gguf::named_gguf`):
//! a folder, a remote reference and a file of another format are not this check's to refuse. The
//! answer for one file is `model_file::soundness::fault_of`; this module adds the shards and the
//! memo (`file_memo`).

use crate::file_memo::FileMemo;
use crate::model_file::gguf::named_gguf;
use crate::model_file::soundness::{FileFault, fault_of};
use std::path::{Path, PathBuf};

/// The first shard of the model file at `path` that is not a whole GGUF, with what is wrong with
/// it; `None` when every shard that is there holds, and for a path that is not a GGUF file. A shard
/// that is not there is not judged here: a missing part is the availability's question.
pub(crate) fn artifact_fault(path: &Path) -> Option<(PathBuf, FileFault)> {
    if !named_gguf(path) || !path.is_file() {
        return None;
    }
    crate::backend_kind::artifacts::artifact_files(path)
        .into_iter()
        .find_map(|shard| file_fault(&shard).map(|fault| (shard, fault)))
}

/// The refusal of a file [`artifact_fault`] found wrong: its path, the fault's word and its words.
pub(crate) fn refusal(path: PathBuf, fault: FileFault) -> crate::product::ProductError {
    crate::product::ProductError::ModelFileUnsound {
        path,
        fault: fault.code(),
        reason: fault.to_string(),
    }
}

/// The fault of one file, from the memo when its version is known.
fn file_fault(path: &Path) -> Option<FileFault> {
    static FAULTS: FileMemo<Option<FileFault>> = FileMemo::new();
    FAULTS.of(&[path], || fault_of(path))
}
