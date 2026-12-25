//! What was read out of files, kept until one of them changes. The model list plans every row of
//! the catalog again every few seconds, and a plan asks the engine's own files and the model's
//! header what they say: the answer moves only with the file.
//!
//! Start at [`FileMemo::of`]. A version of a file is its length and modification time, and a file
//! that is not there has a version too: it appearing is a change. A file changed within the last
//! [`SETTLED`] is read every time, since a second write in the same tick of the file system's clock
//! would look like no change. No lock is held across a read.

use crate::sync::LockExt;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// The answers a memo keeps at most; past it, it starts again empty.
const KEPT: usize = 512;

/// How long a file has to be unchanged before its answer is kept.
const SETTLED: Duration = Duration::from_secs(2);

/// One version of a file: its length and modification time; `None` when it is not there.
type Version = Option<(u64, SystemTime)>;

/// The answers by the files they were read from, each with the versions it was read at.
type Answers<T> = BTreeMap<Vec<PathBuf>, (Vec<Version>, T)>;

/// The answers of one question about files.
pub(crate) struct FileMemo<T> {
    answers: Mutex<Answers<T>>,
}

impl<T: Clone> FileMemo<T> {
    pub(crate) const fn new() -> Self {
        Self {
            answers: Mutex::new(BTreeMap::new()),
        }
    }

    /// What `read` says of `files`, asked again only when one of them changed.
    pub(crate) fn of<P: AsRef<Path>>(&self, files: &[P], read: impl FnOnce() -> T) -> T {
        self.try_of(files, || Ok::<T, std::convert::Infallible>(read()))
            .unwrap_or_else(|never| match never {})
    }

    /// [`Self::of`] for a read that can fail; a failure is not kept.
    pub(crate) fn try_of<P: AsRef<Path>, E>(
        &self,
        files: &[P],
        read: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        // Before the read: a change that lands during it leaves an old version beside the answer.
        let Some(versions) = files.iter().map(|file| version(file.as_ref())).collect() else {
            return read();
        };
        let key: Vec<PathBuf> = files.iter().map(|file| file.as_ref().into()).collect();
        if let Some((seen, answer)) = self.answers.lock_recover().get(&key)
            && *seen == versions
        {
            return Ok(answer.clone());
        }
        let answer = read()?;
        let mut answers = self.answers.lock_recover();
        if answers.len() >= KEPT {
            answers.clear();
        }
        answers.insert(key, (versions, answer.clone()));
        Ok(answer)
    }
}

/// The version of `file` an answer can be kept under; `None` for one that changed just now or has
/// no modification time.
fn version(file: &Path) -> Option<Version> {
    let Ok(found) = std::fs::metadata(file) else {
        return Some(None);
    };
    let modified = found.modified().ok()?;
    let settled = SystemTime::now()
        .duration_since(modified)
        .is_ok_and(|age| age >= SETTLED);
    settled.then_some(Some((found.len(), modified)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use std::cell::Cell;

    /// Writes `text` with a modification time `age` seconds ago.
    fn write(path: &Path, text: &str, age: u64) {
        std::fs::write(path, text).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }

    #[test]
    fn files_are_read_once_until_one_of_them_changes_or_appears() {
        let temp = TempDir::new("file-memo");
        let files = [temp.join("a"), temp.join("b")];
        let memo = FileMemo::new();
        let reads = Cell::new(0);
        let ask = || {
            memo.of(&files, || {
                reads.set(reads.get() + 1);
                files
                    .each_ref()
                    .map(|file| std::fs::read_to_string(file).unwrap_or_default())
                    .concat()
            })
        };
        write(&files[0], "one", 60);
        assert_eq!((ask(), ask(), reads.get()), ("one".into(), "one".into(), 1));
        write(&files[0], "two", 50);
        assert_eq!((ask(), ask(), reads.get()), ("two".into(), "two".into(), 2));
        write(&files[1], "+b", 50);
        assert_eq!(
            (ask(), ask(), reads.get()),
            ("two+b".into(), "two+b".into(), 3)
        );
        std::fs::remove_file(&files[0]).unwrap();
        assert_eq!((ask(), reads.get()), ("+b".into(), 4));
    }

    #[test]
    fn a_file_changed_just_now_and_a_failed_read_are_not_kept() {
        let temp = TempDir::new("file-memo-new");
        let file = [temp.join("a")];
        let memo = FileMemo::new();
        write(&file[0], "one", 0);
        assert_eq!(memo.of(&file, || 1), 1);
        assert_eq!(memo.of(&file, || 2), 2);
        write(&file[0], "one", 60);
        assert_eq!(memo.try_of(&file, || Err("no")), Err("no"));
        assert_eq!(memo.of(&file, || 3), 3);
        assert_eq!(memo.of(&file, || 4), 3);
    }
}
