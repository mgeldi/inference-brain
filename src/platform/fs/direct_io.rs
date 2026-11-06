//! Copying a large file without leaving it in the page cache: direct I/O where the filesystem
//! has it, and a hint to drop the cached pages where it has not. Windows has neither, so there
//! a file is never direct and dropping cached pages is nothing to do.
use std::fs::File;
use std::io;

/// Whether `error` is a filesystem saying it cannot do direct I/O (the flag or an unaligned
/// transfer), as opposed to a real failure. A transfer that fails like this can be repeated
/// without the flag.
#[cfg(unix)]
pub(crate) fn direct_io_unsupported(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EINVAL | libc::EOPNOTSUPP))
}

#[cfg(windows)]
pub(crate) fn direct_io_unsupported(_error: &io::Error) -> bool {
    false
}

/// Turns direct I/O on for the open `file`, so its writes bypass the page cache; they must then
/// be aligned to the block size. `Ok(true)` when it is on, `Ok(false)` when the filesystem does
/// not support it (the file is left as it was), an error for anything else.
#[cfg(unix)]
pub(crate) fn enable_direct_io(file: &File) -> io::Result<bool> {
    let flags = unix::status_flags(file)?;
    match unix::set_status_flags(file, flags | libc::O_DIRECT) {
        Ok(()) => Ok(true),
        Err(error) if direct_io_unsupported(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
pub(crate) fn enable_direct_io(_file: &File) -> io::Result<bool> {
    Ok(false)
}

/// Turns direct I/O off again for the open `file`, so its next writes may be of any size.
#[cfg(unix)]
pub(crate) fn disable_direct_io(file: &File) -> io::Result<()> {
    let flags = unix::status_flags(file)?;
    unix::set_status_flags(file, flags & !libc::O_DIRECT)
}

#[cfg(windows)]
pub(crate) fn disable_direct_io(_file: &File) -> io::Result<()> {
    Ok(())
}

/// Asks the system to drop the cached pages of `length` bytes of `file` from `offset`, which
/// the caller has already written out. Advice only: the data stays correct either way, but a
/// refusal is reported. A range past the largest offset the system has is clamped to it.
#[cfg(unix)]
pub(crate) fn discard_cached(file: &File, offset: u64, length: u64) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let clamp = |value: u64| libc::off_t::try_from(value).unwrap_or(libc::off_t::MAX);
    // SAFETY: `file` owns an open descriptor for the whole call; `posix_fadvise` reads no memory
    // and, as advice, changes no data.
    let status = unsafe {
        libc::posix_fadvise(
            file.as_raw_fd(),
            clamp(offset),
            clamp(length),
            libc::POSIX_FADV_DONTNEED,
        )
    };
    // `posix_fadvise` returns the error number itself and leaves `errno` alone.
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status))
    }
}

#[cfg(windows)]
pub(crate) fn discard_cached(_file: &File, _offset: u64, _length: u64) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
mod unix {
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;

    /// The status flags of the open file (`F_GETFL`): the ones `open` set and `fcntl` may change.
    pub(super) fn status_flags(file: &File) -> io::Result<libc::c_int> {
        // SAFETY: `file` owns an open descriptor for the whole call; `F_GETFL` takes no argument
        // and reads no memory.
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
        if flags < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(flags)
        }
    }

    pub(super) fn set_status_flags(file: &File, flags: libc::c_int) -> io::Result<()> {
        // SAFETY: `file` owns an open descriptor for the whole call; `F_SETFL` takes the new
        // flags by value and changes only this descriptor's file status flags.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}
