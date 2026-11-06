//! The partial file of a download, held under an exclusive lock for as long as the download needs it.
//!
//! Two downloads of one file would share the partial. Their bytes would interleave, one of them
//! would delete the file under the other, and the one that finished first could publish an inode
//! the other was still writing: a file whose bytes nobody verified. [`Part`] is the door that keeps
//! that from happening: the partial is opened (private, created when it is not there) and locked
//! (`flock`, `LockFileEx` on Windows) and the lock lives until the `Part` drops. The hub client
//! keeps the `Part` through the digest and the publish; the installer's `get_file` lets go when
//! the transfer ends, before its caller takes the digest of a file nobody else stages. A second
//! download in this process, a second service on the same folders or another process finds the
//! lock taken.
//!
//! The lock is taken on the open file and then checked against the name: a partial that was
//! published while this opener waited is another file by then, and is not written. That recheck
//! (`still_named`) is the only guard between two processes. Start at [`Part::lock`].
//!
//! Platforms: Unix and Windows. The identity of a file is its device and inode on Unix, its volume
//! serial number and file index on Windows.

use crate::platform::fs::{PrivateOpen, lock_contended, lock_exclusive, private_file};
use std::fs::File;
use std::io::{self, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// How often an open that finds its file replaced under it tries again.
const OPEN_TRIES: usize = 3;

/// The staged partial of a download, held under an exclusive lock until it is dropped.
pub(in crate::product) struct Part {
    path: PathBuf,
    /// The open, locked file. Visible to the product's tests, which read the identity of the
    /// handle; code reads and writes through [`Part::file`].
    pub(in crate::product) file: File,
}

impl Part {
    /// Opens (creating it, private) and locks the partial at `path`. `Ok(None)` when another
    /// download holds the lock.
    ///
    /// The lock is taken on the open file and only then checked against the name, in two steps
    /// ([`open_private`] and [`named_at`]): an opener that reached an inode before another job
    /// published it must not write into the published file. A name that no longer states the opened
    /// inode is a reason to open again, and [`OPEN_TRIES`] rounds of that is the end of it.
    pub(in crate::product) fn lock(path: &Path) -> io::Result<Option<Self>> {
        Self::lock_with(path, open_private)
    }

    /// [`Part::lock`] taking its handle from `open`. The one production opener is
    /// [`open_private`]; the seam is there so that a test can stand the window the recheck covers —
    /// a handle opened **before** the name moved on — inside one process, and fail when the recheck
    /// is skipped.
    pub(in crate::product) fn lock_with(
        path: &Path,
        mut open: impl FnMut(&Path) -> io::Result<File>,
    ) -> io::Result<Option<Self>> {
        for _ in 0..OPEN_TRIES {
            let file = open(path)?;
            match lock_exclusive(&file) {
                // Contended: this is another download's partial, and the answer is "not now".
                Err(error) if lock_contended(&error) => return Ok(None),
                Err(error) => return Err(error),
                Ok(()) => {}
            }
            if named_at(&file, path)? {
                return Ok(Some(Self {
                    path: path.to_owned(),
                    file,
                }));
            }
        }
        Err(io::Error::other(
            "the staged partial was replaced again and again while it was being locked",
        ))
    }

    /// Where the partial is staged.
    pub(in crate::product) fn path(&self) -> &Path {
        &self.path
    }

    /// The partial itself: reads for the digest, writes for the transfer.
    pub(in crate::product) fn file(&mut self) -> &mut File {
        &mut self.file
    }

    /// How many bytes the partial holds.
    pub(in crate::product) fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }

    /// Empties the partial and puts the cursor at its start: the file starts over.
    pub(in crate::product) fn restart(&mut self) -> io::Result<()> {
        self.file.set_len(0)?;
        self.seek(0)
    }

    /// Puts the cursor `at` bytes into the partial, where the next write continues it.
    pub(in crate::product) fn seek(&mut self, at: u64) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(at)).map(drop)
    }
}

/// The open step of [`Part::lock`]: the staged partial at `path`, created when it is not there, in
/// the mode of a private file. **Not** locked: the lock is [`lock_exclusive`], and the verdict on
/// the name is [`named_at`]. Two processes, one name: the file a round reaches can be published,
/// moved or deleted between these two steps, and only the pair of them says whose bytes this is.
pub(in crate::product) fn open_private(path: &Path) -> io::Result<File> {
    private_file(path, PrivateOpen::OpenOrCreate)
}

/// The recheck that closes a lock: an exclusive lock taken on `file` is only good for the file
/// `path` still names. `false` is the answer for a handle on an inode the name moved away from, and
/// [`Part::lock`] opens again.
fn named_at(file: &File, path: &Path) -> io::Result<bool> {
    still_named(file, path)
}

/// Whether `path` still names the file `file` is open on.
#[cfg(unix)]
pub(in crate::product) fn still_named(file: &File, path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let held = file.metadata()?;
    match std::fs::symlink_metadata(path) {
        Ok(named) => Ok(named.dev() == held.dev() && named.ino() == held.ino()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether `path` still names the file `file` is open on.
#[cfg(windows)]
pub(in crate::product) fn still_named(file: &File, path: &Path) -> io::Result<bool> {
    let held = crate::platform::fs::information(file)?;
    let held = (
        u64::from(held.dwVolumeSerialNumber),
        u64::from(held.nFileIndexHigh) << 32 | u64::from(held.nFileIndexLow),
    );
    match crate::platform::fs::identity(path) {
        Ok(named) => Ok(named == held),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
