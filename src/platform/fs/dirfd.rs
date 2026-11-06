//! Directory-anchored file access. Every name is resolved against an open directory descriptor
//! and a symlink in the last component is refused, so replacing a path with a link between a
//! check and the use cannot redirect an open, a rename, a removal or a stat.
use super::c_string;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd};
use std::path::Path;

/// Mode of a file or directory these calls create: private to the owner, whatever the umask.
const PRIVATE_FILE: libc::c_uint = 0o600;
const PRIVATE_DIRECTORY: libc::mode_t = 0o700;

/// How [`open_nofollow_at`] opens an entry. Every way refuses a symlink and does not leak the
/// descriptor into a child process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenAt {
    /// A directory, read-only.
    Directory,
    /// An existing file, read-only; a FIFO is opened without waiting for a writer.
    Read,
    /// A file for appending, created private when missing; a FIFO is opened without waiting for
    /// a reader.
    Append,
    /// An existing file, write-only.
    Write,
    /// A file that must not exist yet, write-only, created private. A file already there is
    /// `ErrorKind::AlreadyExists`.
    CreateNew,
}

impl OpenAt {
    fn flags(self) -> libc::c_int {
        let way = match self {
            OpenAt::Directory => libc::O_RDONLY | libc::O_DIRECTORY,
            OpenAt::Read => libc::O_RDONLY | libc::O_NONBLOCK,
            OpenAt::Append => libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT | libc::O_NONBLOCK,
            OpenAt::Write => libc::O_WRONLY,
            OpenAt::CreateNew => libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        };
        way | libc::O_NOFOLLOW | libc::O_CLOEXEC
    }
}

/// What a stat of a directory entry says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EntryStat {
    /// The device the entry lives on, with `inode` the entry's identity.
    pub(crate) device: u64,
    pub(crate) inode: u64,
    /// A regular file: not a directory, a link, a FIFO or a socket.
    pub(crate) is_regular_file: bool,
}

/// Opens the directory at `path` read-only. A symlink as the last component is refused, so the
/// descriptor is the directory that is there, not one a link points to.
pub(crate) fn open_dir_nofollow(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
}

/// Opens `name` below the directory `dir` the way `how` says, without following a symlink. The
/// name is one entry of `dir`; a name with a NUL byte is `ErrorKind::InvalidInput`.
pub(crate) fn open_nofollow_at(dir: &File, name: &OsStr, how: OpenAt) -> io::Result<File> {
    let name = c_string(name)?;
    // SAFETY: `dir` owns an open descriptor for the whole call and `name` is a NUL-terminated
    // string that outlives it; the mode is read only when the flags create a file.
    let descriptor =
        unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), how.flags(), PRIVATE_FILE) };
    if descriptor < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `openat` returned a new descriptor that nothing else owns.
    Ok(unsafe { File::from_raw_fd(descriptor) })
}

/// Creates the directory `name` below `dir`, private to the owner whatever the umask. `Ok(true)`
/// when it was created, `Ok(false)` when it was already there (untouched).
pub(crate) fn make_dir_at(dir: &File, name: &OsStr) -> io::Result<bool> {
    let name = c_string(name)?;
    // SAFETY: `dir` owns an open descriptor for the whole call and `name` is a NUL-terminated
    // string that outlives it.
    if unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), PRIVATE_DIRECTORY) } == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::AlreadyExists {
        Ok(false)
    } else {
        Err(error)
    }
}

/// Renames the entry `from` of `dir` to `to` in the same directory, replacing what `to` was. The
/// entry itself is renamed even when it is a symlink.
pub(crate) fn rename_at(dir: &File, from: &OsStr, to: &OsStr) -> io::Result<()> {
    let (from, to) = (c_string(from)?, c_string(to)?);
    // SAFETY: `dir` owns an open descriptor for the whole call, used for both names, and both
    // names are NUL-terminated strings that outlive it.
    let renamed =
        unsafe { libc::renameat(dir.as_raw_fd(), from.as_ptr(), dir.as_raw_fd(), to.as_ptr()) };
    if renamed == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Removes the file `name` of `dir` (a symlink is removed, not followed). A directory is an
/// error.
pub(crate) fn unlink_at(dir: &File, name: &OsStr) -> io::Result<()> {
    let name = c_string(name)?;
    // SAFETY: `dir` owns an open descriptor for the whole call and `name` is a NUL-terminated
    // string that outlives it; flags 0 removes a file and never a directory.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Stats the entry `name` of `dir`. A symlink is described itself and not followed, so it is
/// never a regular file.
pub(crate) fn stat_nofollow_at(dir: &File, name: &OsStr) -> io::Result<EntryStat> {
    let name = c_string(name)?;
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `dir` owns an open descriptor and `name` is a NUL-terminated string, both valid for
    // the call, and `stat` points to writable storage for one `libc::stat`.
    let result = unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful `fstatat` initialized every field of the `libc::stat`.
    let stat = unsafe { stat.assume_init() };
    // why: the device and inode numbers are unsigned 64-bit on Linux and may be another width or
    // sign on other targets; the cast is to the one width this API states.
    #[allow(clippy::unnecessary_cast, clippy::cast_sign_loss)]
    let entry = EntryStat {
        device: stat.st_dev as u64,
        inode: stat.st_ino as u64,
        is_regular_file: stat.st_mode & libc::S_IFMT == libc::S_IFREG,
    };
    Ok(entry)
}
