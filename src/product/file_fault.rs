//! Whether the model file of a card is a whole GGUF (WIN-210), asked of every shard of a split
//! model, and remembered per version of each file so that the catalog summary a window polls reads
//! a table once per change of the file and not once per poll.
//!
//! Start at [`artifact_fault`]. Only a file **named** like a GGUF is judged (`gguf::named_gguf`):
//! a folder, a remote reference and a file of another format are not this check's to refuse. The
//! answer for one file is `model_file::soundness::fault_of`; this module adds the shards and the
//! memo. A version is the file's length and modification time: a file that is replaced, grown or
//! cut is read again.
//!
//! The memo's lock is never held across a read of a file: the version is taken, the memo asked,
//! released, the file read, and the answer stored.

use crate::model_file::gguf::named_gguf;
use crate::model_file::soundness::{FileFault, fault_of};
use crate::sync::LockExt;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

/// The files the memo keeps at most; past it, it starts again empty.
const MEMO_FILES: usize = 512;

/// One version of a file: its length and its modification time.
type Version = (u64, Option<SystemTime>);

/// The answer per file: the version it was read at, and what was found.
type Memo = HashMap<PathBuf, (Version, Option<FileFault>)>;

/// The answer per file and version.
static MEMO: LazyLock<Mutex<Memo>> = LazyLock::new(|| Mutex::new(HashMap::new()));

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
    let found = std::fs::metadata(path).ok()?;
    let version = (found.len(), found.modified().ok());
    let known = MEMO
        .lock_recover()
        .get(path)
        .filter(|(seen, _)| *seen == version)
        .map(|(_, fault)| *fault);
    if let Some(fault) = known {
        return fault;
    }
    let fault = fault_of(path);
    let mut memo = MEMO.lock_recover();
    if memo.len() >= MEMO_FILES {
        memo.clear();
    }
    memo.insert(path.to_path_buf(), (version, fault));
    fault
}
