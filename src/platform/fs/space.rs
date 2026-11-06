//! How much room the filesystem holding a path has, and (on Linux) whether it lives in memory.
use std::io;
use std::path::Path;

/// Bytes a process without special privileges can still write to the filesystem holding `path`.
/// The path must exist; an error is the system's.
#[cfg(unix)]
pub(crate) fn free_bytes(path: &Path) -> io::Result<u64> {
    let name = super::c_string(path.as_os_str())?;
    let mut space = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `name` is a NUL-terminated string that outlives the call and `space` points to
    // writable storage for one `libc::statvfs`.
    if unsafe { libc::statvfs(name.as_ptr(), space.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful `statvfs` initialized the whole struct.
    let space = unsafe { space.assume_init() };
    Ok(space.f_bavail.saturating_mul(space.f_frsize))
}

#[cfg(windows)]
pub(crate) fn free_bytes(path: &Path) -> io::Result<u64> {
    let name = super::wide(path)?;
    let mut available = 0;
    let mut total = 0;
    let mut free = 0;
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call and the three
    // outputs point to writable `u64`s.
    let result = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut available,
            &mut total,
            &mut free,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(available)
    }
}

/// What holds a filesystem's data, as far as a caller that must not use memory for storage cares.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilesystemKind {
    /// `tmpfs`: RAM (and swap).
    Tmpfs,
    /// `ramfs`: RAM only, without a size limit.
    Ramfs,
    /// Anything else, a disk filesystem in particular.
    Other,
}

/// The kind of the filesystem holding `path`. The path must exist; an error is the system's.
#[cfg(target_os = "linux")]
pub(crate) fn filesystem_kind(path: &Path) -> io::Result<FilesystemKind> {
    const RAMFS_MAGIC: u64 = 0x858458f6;
    let name = super::c_string(path.as_os_str())?;
    let mut filesystem = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `name` is a NUL-terminated string that outlives the call and `filesystem` points
    // to writable storage for one `libc::statfs`.
    if unsafe { libc::statfs(name.as_ptr(), filesystem.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful `statfs` initialized the whole struct.
    let filesystem = unsafe { filesystem.assume_init() };
    if filesystem.f_type == libc::TMPFS_MAGIC {
        Ok(FilesystemKind::Tmpfs)
    } else if u64::try_from(filesystem.f_type).is_ok_and(|kind| kind == RAMFS_MAGIC) {
        Ok(FilesystemKind::Ramfs)
    } else {
        Ok(FilesystemKind::Other)
    }
}
