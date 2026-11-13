//! Opening a file whose path somebody else chose, to read its bytes: `open_regular_within`.
//!
//! The path of an engine's program or of a file beside it comes from a registration or a catalog,
//! so it may name a FIFO (an open waits for a writer who may never come), a device (`/dev/zero`
//! never ends) or a file of a size nobody can scan. This opens only a regular file of at most the
//! given size, following symbolic links (a shared library is usually a link to its versioned
//! name), and never waits: on Unix the file is opened non-blocking, so a read of a regular file
//! that would block (some `/proc` files do) fails with `WouldBlock` instead of hanging. Covers
//! Unix and Windows; the Windows open of a file does not wait.
//!
//! `flush_regular` syncs a file the caller may hold open only for reading: Windows refuses
//! `FlushFileBuffers` on a handle without write access (`ERROR_ACCESS_DENIED`, os error 5), so the
//! flush opens the path again for writing, refusing a link, and syncs that handle.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

/// Opens the regular file at `path` for reading when it is at most `limit` bytes long. The kind of
/// the error says why not: `NotFound` for a path that is not there (a link to nothing included),
/// `InvalidInput` for anything but a regular file (a FIFO, a device, a directory), `FileTooLarge`
/// for a file past `limit`. A file that grows past `limit` after the open is the reader's to cut
/// short; this checks the size once, before the read and again on the opened file.
pub(crate) fn open_regular_within(path: &Path, limit: u64) -> io::Result<File> {
    // Before the open, so that opening a FIFO or a device is never tried: the check follows links.
    check(&std::fs::metadata(path)?, limit)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A FIFO swapped in for the file between the check and the open still opens at once.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    // The file that was opened is the one judged: the path may have changed since the first look.
    check(&file.metadata()?, limit)?;
    Ok(file)
}

/// Syncs the existing regular file at `path` to disk. The file is opened for writing (never
/// created, never truncated) without following a link, because a handle opened only for reading
/// cannot be flushed on Windows. `InvalidInput` for anything but a regular file.
pub(crate) fn flush_regular(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        options
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be a regular file",
        ));
    }
    file.sync_all()
}

fn check(metadata: &Metadata, limit: u64) -> io::Result<()> {
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be a regular file",
        ));
    }
    if metadata.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "file is longer than the limit",
        ));
    }
    Ok(())
}
