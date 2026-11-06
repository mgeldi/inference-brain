//! Bounded, cancellable durable copy of an already captured cache file.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const CHUNK: usize = 16 * 1024 * 1024;
const ALIGN: usize = 4096;

/// A durable copy that failed, with the operating-system error it failed with: its text is the
/// error's own and its source chain is the error's.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CopyError {
    /// The copy failed before the rename: the destination still holds its old bytes.
    #[error(transparent)]
    Unpublished(io::Error),
    /// The rename already made the new bytes visible and only the directory sync after it
    /// failed.
    #[error(transparent)]
    Published(io::Error),
}

impl CopyError {
    /// Whether the rename already made the new bytes visible, so that a failure now leaves them
    /// in place under the old metadata.
    pub(crate) fn published(&self) -> bool {
        matches!(self, Self::Published(_))
    }
}
impl From<io::Error> for CopyError {
    fn from(error: io::Error) -> Self {
        Self::Unpublished(error)
    }
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        // best effort: if this fails the temporary stays beside the destination, uniquely named
        let _ = fs::remove_file(&self.0);
    }
}

/// A `CHUNK` of bytes whose address is a multiple of `ALIGN`, as direct I/O needs.
struct AlignedBuffer {
    storage: Vec<u8>,
    start: usize,
}
impl AlignedBuffer {
    fn new() -> io::Result<Self> {
        let mut storage = Vec::new();
        storage
            .try_reserve_exact(CHUNK + ALIGN)
            .map_err(|_| io::Error::other("allocate writeback buffer"))?;
        storage.resize(CHUNK + ALIGN, 0);
        // The padding in front is less than `ALIGN`, so `CHUNK` bytes always remain behind it.
        let start = storage.as_ptr().align_offset(ALIGN);
        if start >= ALIGN {
            return Err(io::Error::other("align writeback buffer"));
        }
        Ok(Self { storage, start })
    }
    fn bytes(&mut self) -> &mut [u8] {
        &mut self.storage[self.start..self.start + CHUNK]
    }
}

fn check_cancel(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "cache writeback cancelled",
        ))
    } else {
        Ok(())
    }
}

/// Creates a uniquely named private temporary file beside `destination`.
fn create_temporary(destination: &Path) -> io::Result<(File, Temporary)> {
    for _ in 0..16 {
        let path = crate::platform::fs::temp_sibling(destination);
        match crate::platform::fs::private_file(&path, crate::platform::fs::PrivateOpen::CreateNew)
        {
            Ok(file) => return Ok((file, Temporary(path))),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("allocate writeback temporary file"))
}

/// Copies the first `length` bytes of `source` into `target`, a chunk at a time, checking for
/// cancellation before each chunk.
fn copy_bytes(
    source: &mut File,
    target: &mut File,
    length: u64,
    cancel: &AtomicBool,
) -> io::Result<()> {
    // First own the inode with an ordinary create_new. Linux can create a file
    // and then reject O_DIRECT during open; retrying create_new would orphan it.
    let mut direct = crate::platform::fs::enable_direct_io(target)?;
    let mut buffer = AlignedBuffer::new()?;
    source.seek(SeekFrom::Start(0))?;
    let mut copied = 0;
    while copied < length {
        check_cancel(cancel)?;
        let count = crate::units::saturating_usize((length - copied).min(CHUNK as u64));
        let bytes = buffer.bytes();
        source.read_exact(&mut bytes[..count])?;
        let padded = count.div_ceil(ALIGN) * ALIGN;
        bytes[count..padded].fill(0);
        let result = target.write_all(&bytes[..if direct { padded } else { count }]);
        match result {
            Err(error) if direct && crate::platform::fs::direct_io_unsupported(&error) => {
                // Clearing O_DIRECT permits the bounded buffered fallback on this same file.
                crate::platform::fs::disable_direct_io(target)?;
                direct = false;
                target.seek(SeekFrom::Start(copied))?;
                target.write_all(&bytes[..count])?;
            }
            result => result?,
        }
        if !direct {
            target.sync_all()?;
            // Advisory: the range just written is on disk, so its cached pages can go.
            crate::platform::fs::discard_cached(target, copied, count as u64)?;
        }
        copied += count as u64;
    }
    Ok(())
}

/// Copy without retaining another full checkpoint in dirty page cache. Direct
/// I/O uses aligned blocks; unsupported filesystems flush and evict each chunk.
/// Once rename starts cancellation is deferred until metadata has been committed
/// by the caller. An in-progress kernel write/fsync cannot be force-interrupted.
pub(crate) fn copy_atomic(
    source: &mut File,
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<(), CopyError> {
    copy_with_directory_sync(source, destination, cancel, |parent| {
        crate::platform::fs::sync_directory(parent)
    })
}

fn copy_with_directory_sync(
    source: &mut File,
    destination: &Path,
    cancel: &AtomicBool,
    sync_directory: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), CopyError> {
    check_cancel(cancel)?;
    let before = source.metadata()?;
    if !before.is_file() {
        return Err(io::Error::other("writeback source must be a regular file").into());
    }
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::other("cache destination has no parent"))?;
    let (mut target, temporary) = create_temporary(destination)?;
    copy_bytes(source, &mut target, before.len(), cancel)?;
    let after = source.metadata()?;
    let mut extra = [0];
    if after.len() != before.len()
        || after.modified()? != before.modified()?
        || source.read(&mut extra)? != 0
    {
        return Err(io::Error::other("captured checkpoint changed during writeback").into());
    }
    target.set_len(before.len())?;
    target.sync_all()?;
    check_cancel(cancel)?;
    crate::platform::fs::replace(&temporary.0, destination)?;
    sync_directory(parent).map_err(CopyError::Published)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(unix)]
    #[test]
    fn copy_is_exact_atomic_and_private_even_with_a_partial_direct_io_block() {
        let temp = TempDir::new("writeback-copy");
        let root = temp.path();
        let source = root.join("source");
        let destination = root.join("parent.state");
        let bytes = vec![71; 16 * 1024 * 1024 + 123];
        fs::write(&source, &bytes).unwrap();
        fs::write(&destination, b"previous good checkpoint").unwrap();
        let mut fd = File::open(&source).unwrap();
        copy_atomic(&mut fd, &destination, &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), bytes);
        assert_eq!(
            fs::metadata(&destination).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    }

    /// The error says what its operating-system error says, once, whether or not the rename had
    /// happened, and keeps the answer to "did the new bytes become visible".
    #[test]
    fn a_copy_error_has_the_text_of_its_io_error_once_and_knows_whether_it_published() {
        let io = || io::Error::other("distinctive io failure");
        for (error, published) in [
            (CopyError::from(io()), false),
            (CopyError::Unpublished(io()), false),
            (CopyError::Published(io()), true),
        ] {
            assert_eq!(error.to_string(), "distinctive io failure");
            assert_eq!(crate::testkit::error_chain(&error), error.to_string());
            assert_eq!(error.published(), published, "{error:?}");
        }
    }

    #[test]
    fn the_buffer_is_one_whole_aligned_chunk_that_can_be_filled_and_reused() {
        let mut buffer = AlignedBuffer::new().unwrap();

        let bytes = buffer.bytes();
        assert_eq!(bytes.len(), CHUNK);
        assert_eq!(bytes.as_ptr() as usize % ALIGN, 0);
        bytes[0] = 1;
        bytes[CHUNK - 1] = 2;
        let bytes = buffer.bytes();
        assert_eq!((bytes[0], bytes[CHUNK - 1]), (1, 2));
    }

    #[test]
    fn postrename_failure_reports_publication_for_identity_invalidation() {
        let temp = TempDir::new("writeback-published");
        let root = temp.path();
        let source = root.join("source");
        let destination = root.join("parent.state");
        fs::write(&source, b"new state").unwrap();
        fs::write(&destination, b"old state").unwrap();
        let error = copy_with_directory_sync(
            &mut File::open(&source).unwrap(),
            &destination,
            &AtomicBool::new(false),
            |_| Err(io::Error::other("injected directory fsync failure")),
        )
        .unwrap_err();
        assert!(
            error.published(),
            "a caller must not keep old identity after the rename"
        );
        assert_eq!(fs::read(destination).unwrap(), b"new state");
    }

    #[test]
    fn cancellation_retains_old_checkpoint_and_unrelated_temporary_files() {
        let temp = TempDir::new("writeback-cancel");
        let root = temp.path();
        let source = root.join("source");
        let destination = root.join("parent.state");
        fs::write(&source, b"new checkpoint").unwrap();
        fs::write(&destination, b"old checkpoint").unwrap();
        let operator = root.join("parent.state.copy-tmp");
        File::create(&operator)
            .unwrap()
            .write_all(b"operator file")
            .unwrap();
        assert!(
            copy_atomic(
                &mut File::open(&source).unwrap(),
                &destination,
                &AtomicBool::new(true)
            )
            .is_err()
        );
        assert_eq!(fs::read(destination).unwrap(), b"old checkpoint");
        assert_eq!(fs::read(operator).unwrap(), b"operator file");
        assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    }
}
