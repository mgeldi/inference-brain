//! Private storage, process-lifetime locks and durable atomic replacement. On Unix also the
//! per-user directory below a shared parent: created private or refused, never repaired
//! (`ensure_user_dir`).

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

mod atomic;
pub(crate) use atomic::{
    Mode, next_sequence, resolve_symlink, temp_sibling, was_published, write_atomic,
    write_atomic_guarded, write_new_guarded,
};
mod canonical;
pub(crate) use canonical::{canonical_path, ordinary_path};
#[cfg(all(test, windows))]
mod sparse;
#[cfg(all(test, windows))]
pub(crate) use sparse::mark_sparse;
mod direct_io;
pub(crate) use direct_io::{
    direct_io_unsupported, disable_direct_io, discard_cached, enable_direct_io,
};
#[cfg(unix)]
mod dirfd;
#[cfg(unix)]
pub(crate) use dirfd::{
    EntryStat, OpenAt, make_dir_at, open_dir_nofollow, open_nofollow_at, rename_at,
    stat_nofollow_at, unlink_at,
};
#[cfg(windows)]
mod endpoint;
#[cfg(windows)]
pub(crate) use endpoint::is_unix_socket_endpoint;
#[cfg(all(test, unix))]
pub(crate) mod injection;
#[cfg(windows)]
mod private_dacl;
mod regular;
pub(crate) use regular::{flush_regular, open_regular_within};
mod space;
pub(crate) use space::free_bytes;
#[cfg(test)]
pub(crate) mod timestamps;
#[cfg(target_os = "linux")]
pub(crate) use space::{FilesystemKind, filesystem_kind};

#[cfg(unix)]
pub(crate) use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
#[cfg(unix)]
mod named_dir;
#[cfg(unix)]
pub(crate) use named_dir::ensure_named_dir;
#[cfg(all(test, unix))]
mod test_uid;
#[cfg(all(test, unix))]
pub(crate) use test_uid::use_effective_uid;
#[cfg(unix)]
mod user_dir;
#[cfg(unix)]
pub(crate) use user_dir::{UserDirError, ensure_user_dir};

/// The user id this process acts as: what a new file is owned by.
#[cfg(unix)]
pub(crate) fn effective_uid() -> u32 {
    #[cfg(test)]
    if let Some(uid) = test_uid::current() {
        return uid;
    }
    // SAFETY: `geteuid` has no preconditions and no side effects.
    unsafe { libc::geteuid() }
}

/// Whether this process runs as root. Root ignores file permissions, so a test that needs a
/// refused write skips itself.
#[cfg(all(test, unix))]
pub(crate) fn is_root() -> bool {
    effective_uid() == 0
}

/// Whether `metadata` describes something owned by the user this process acts as: the check that
/// a directory, lock or socket found on disk was made by this user and not planted by another.
#[cfg(unix)]
pub(crate) fn owned_by_current_user(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.uid() == effective_uid()
}

/// A path or name as a C string: a NUL byte cannot be passed to the system, so it is an
/// `InvalidInput` error and never a truncated name.
#[cfg(unix)]
fn c_string(value: &std::ffi::OsStr) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(value.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains a null byte"))
}

/// Takes the exclusive, non-blocking lock on `file`; it is held until the file is closed. A lock
/// someone else holds is an error that [`lock_contended`] recognises.
pub(crate) fn lock_exclusive(file: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: `file` owns an open descriptor for the whole call; `flock` reads no memory.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
        };
        // SAFETY: `OVERLAPPED` is a C struct of integers and a handle, valid when all zero, which
        // is also the offset 0 the lock starts at.
        let mut overlapped = unsafe { std::mem::zeroed() };
        // SAFETY: `file` owns an open handle for the whole call; `overlapped` is a live local
        // that the call may write. The handle is synchronous and the lock fails immediately, so
        // the call completes before it returns and keeps no pointer to `overlapped`.
        if unsafe {
            LockFileEx(
                file.as_raw_handle(),
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut overlapped,
            )
        } != 0
        {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}
pub(crate) fn lock_contended(error: &io::Error) -> bool {
    #[cfg(unix)]
    {
        error
            .raw_os_error()
            .is_some_and(|code| code == libc::EWOULDBLOCK || code == libc::EAGAIN)
    }
    #[cfg(windows)]
    {
        matches!(error.raw_os_error(), Some(33 | 158))
    }
}
pub(crate) fn replace(source: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::rename(source, destination)
    }
    #[cfg(windows)]
    {
        let source = wide(source)?;
        let destination = wide(destination)?;
        // NTFS refuses to replace a file while any handle has it open: a reader of the same state
        // file, the indexer or a virus scan. Such a refusal is waited out, briefly and bounded.
        let mut delays = REPLACE_RETRY_MS.iter();
        loop {
            match move_replacing(&source, &destination) {
                Err(error) if held_open(&error) => match delays.next() {
                    Some(ms) => std::thread::sleep(std::time::Duration::from_millis(*ms)),
                    None => return Err(error),
                },
                done => return done,
            }
        }
    }
}

/// The waits between the tries of a replacement the target's open handles refused: 1.3 s in all.
#[cfg(windows)]
const REPLACE_RETRY_MS: [u64; 7] = [10, 20, 40, 80, 160, 320, 640];

/// An access, sharing or lock refusal: what an open handle on the target answers a replacement.
#[cfg(windows)]
fn held_open(error: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
    };
    matches!(
        error
            .raw_os_error()
            .and_then(|code| u32::try_from(code).ok()),
        Some(ERROR_ACCESS_DENIED | ERROR_LOCK_VIOLATION | ERROR_SHARING_VIOLATION)
    )
}

/// One `MoveFileExW` that replaces `destination` and returns once the move is on disk.
#[cfg(windows)]
fn move_replacing(source: &[u16], destination: &[u16]) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    // SAFETY: both paths are NUL-terminated UTF-16 strings (`wide` rejects an embedded NUL)
    // that outlive the call, which only reads them.
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } != 0
    {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
/// Moves `source` to `destination` only if nothing is there: `AlreadyExists` otherwise, and both
/// files as they were. On Unix the new name is made with a hard link, which fails atomically when
/// the name is taken (a dangling symlink counts), and the old name is then removed; where hard
/// links are refused the destination is checked first and `source` is renamed. On Windows it is
/// `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`.
pub(crate) fn publish_new(source: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        match std::fs::hard_link(source, destination) {
            Ok(()) => {
                // best effort: the new name is in place; what is left is the staged copy's name.
                let _ = std::fs::remove_file(source);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(error),
            Err(_) => {
                if std::fs::symlink_metadata(destination).is_ok() {
                    return Err(io::Error::from(io::ErrorKind::AlreadyExists));
                }
                std::fs::rename(source, destination)
            }
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
        let source = wide(source)?;
        let destination = wide(destination)?;
        // SAFETY: both paths are NUL-terminated UTF-16 strings (`wide` rejects an embedded NUL)
        // that outlive the call, which only reads them.
        if unsafe {
            MoveFileExW(
                source.as_ptr(),
                destination.as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        } != 0
        {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    // Windows replacement uses MOVEFILE_WRITE_THROUGH; directory handles cannot
    // be flushed with FlushFileBuffers. Files are flushed before publication.
    #[cfg(windows)]
    {
        // best effort: nothing is discarded, Windows flushes the directory in `replace`
        let _ = path;
        Ok(())
    }
}
pub(crate) fn private_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.is_dir() {
            return Err(io::Error::other("private directory must not be a symlink"));
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(windows)]
    {
        windows_private_directory(path)
    }
}
/// How [`private_file`] treats a file that is already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrivateOpen {
    /// Create the file; an existing one is an error.
    CreateNew,
    /// Create the file, or open an existing one as it is.
    OpenOrCreate,
    /// Create the file, or open an existing one for appending.
    Append,
}

pub(crate) fn private_file(path: &Path, open: PrivateOpen) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let create_new = open == PrivateOpen::CreateNew;
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .append(open == PrivateOpen::Append)
            .create(!create_new)
            .create_new(create_new)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
    }
    #[cfg(windows)]
    {
        windows_private_file(path, open)
    }
}
/// Opens an existing file for writing, refusing a symlink at `path` instead of following it.
#[cfg(unix)]
pub(crate) fn open_write_nofollow(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}
pub(crate) fn identity(path: &Path) -> io::Result<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::symlink_metadata(path)?;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        let file = open_nofollow(path, false)?;
        let information = information(&file)?;
        Ok((
            information.dwVolumeSerialNumber as u64,
            (information.nFileIndexHigh as u64) << 32 | information.nFileIndexLow as u64,
        ))
    }
}

#[cfg(windows)]
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) {
        return Err(io::Error::other("path contains NUL"));
    }
    Ok(value.into_iter().chain(Some(0)).collect())
}
#[cfg(windows)]
struct Descriptor(windows_sys::Win32::Security::PSECURITY_DESCRIPTOR);
#[cfg(windows)]
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: `self.0` was allocated by the security-descriptor conversion call, which asks
        // for the caller to release it with `LocalFree`, and this is its only release.
        unsafe {
            windows_sys::Win32::Foundation::LocalFree(self.0);
        }
    }
}
#[cfg(windows)]
fn descriptor() -> io::Result<Descriptor> {
    use crate::platform::windows::CurrentUser;
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
    };
    let user = CurrentUser::query()?;
    let mut sid = std::ptr::null_mut();
    // SAFETY: `user.sid()` is the valid SID of `user`, which is alive for the call; `sid` is a
    // live local that receives a string the system allocated.
    if unsafe { ConvertSidToStringSidW(user.sid(), &mut sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut count = 0;
    // SAFETY: `sid` is a NUL-terminated UTF-16 string, so every index up to and including the
    // terminator is readable, and the loop stops at the terminator.
    while unsafe { *sid.add(count) } != 0 {
        count += 1;
    }
    // SAFETY: `sid` holds `count` initialised UTF-16 units before its terminator, and nothing
    // frees or writes it until after the copy.
    let units = unsafe { std::slice::from_raw_parts(sid, count) };
    let sid_string = String::from_utf16_lossy(units);
    // SAFETY: `sid` came from `ConvertSidToStringSidW`, which asks for `LocalFree`, and `units`
    // is not used after this.
    unsafe {
        LocalFree(sid.cast());
    }
    // Protected DACL; inheritable ACEs protect files and subdirectories too.
    let sddl: Vec<u16> = format!("O:{sid_string}D:P(A;OICI;FA;;;{sid_string})")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut sd = std::ptr::null_mut();
    // SAFETY: `sddl` is a NUL-terminated UTF-16 string that outlives the call; `1` is the
    // `SDDL_REVISION_1` the call requires, `sd` is a live local that receives a descriptor the
    // system allocated (released by `Descriptor::drop`), and the size out-parameter is null,
    // which the call allows.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut sd,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(Descriptor(sd))
}
#[cfg(windows)]
pub(crate) fn protect_handle(file: &File) -> io::Result<()> {
    let descriptor = descriptor()?;
    if !owned_as_described(file, &descriptor)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private path is owned by another user",
        ));
    }
    set_protected_dacl(file, &descriptor)
}

/// Whether the owner of `file` is the owner `descriptor` names, which is the current user. An
/// object without an owner SID is not ours.
#[cfg(windows)]
fn owned_as_described(file: &File, descriptor: &Descriptor) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        EqualSid, GetSecurityDescriptorOwner, OWNER_SECURITY_INFORMATION,
    };
    let mut wanted_owner = std::ptr::null_mut();
    let mut defaulted = 0;
    // SAFETY: `descriptor.0` is the live security descriptor `descriptor()` built, whose SDDL
    // names an owner; both out-parameters are live locals.
    let found_owner =
        unsafe { GetSecurityDescriptorOwner(descriptor.0, &mut wanted_owner, &mut defaulted) };
    if found_owner == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut owner = std::ptr::null_mut();
    let mut existing = std::ptr::null_mut();
    // SAFETY: `file` owns an open handle for the whole call; the three unused out-parameters are
    // null, which the call allows for information not asked for, and `owner` and `existing` are
    // live locals. On success `owner` points into the descriptor `existing` that the system
    // allocated.
    let code = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut existing,
        )
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code.cast_signed()));
    }
    let owned = !owner.is_null() && {
        // SAFETY: `owner` is non-null and points into `existing`, which is not freed until after
        // this call; `wanted_owner` points into `descriptor`, which the caller keeps alive for
        // this whole function; both are valid SIDs.
        unsafe { EqualSid(owner, wanted_owner) != 0 }
    };
    // SAFETY: `existing` was allocated by `GetSecurityInfo`, which asks for `LocalFree`, and
    // `owner` is not used after this.
    unsafe {
        windows_sys::Win32::Foundation::LocalFree(existing);
    }
    Ok(owned)
}

/// Gives `file` the protected DACL `descriptor` carries, unless it has it already (`private_dacl`).
#[cfg(windows)]
fn set_protected_dacl(file: &File, descriptor: &Descriptor) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
    };
    let mut dacl = std::ptr::null_mut();
    let mut present = 0;
    let mut defaulted = 0;
    // SAFETY: `descriptor.0` is the live security descriptor `descriptor()` built, and the three
    // out-parameters are live locals; `dacl` points into the descriptor.
    let found_dacl =
        unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut dacl, &mut defaulted) };
    if found_dacl == 0 {
        return Err(io::Error::last_os_error());
    }
    // The descriptor's SDDL always carries a DACL. A missing or null one would reach
    // `SetSecurityInfo` as "everyone has full access", so it fails closed.
    if present == 0 || dacl.is_null() {
        return Err(io::Error::other("private descriptor has no DACL"));
    }
    // A list that cannot be read is set anew.
    if private_dacl::stands_already(file, dacl).unwrap_or(false) {
        return Ok(());
    }
    // SAFETY: `file` owns an open handle for the whole call; `dacl` is non-null (checked above)
    // and points into `descriptor`, which the caller keeps alive until this function returns,
    // and every other pointer is null for information not set.
    let code = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        )
    };
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.cast_signed()))
    }
}
#[cfg(windows)]
pub(crate) fn information(
    file: &File,
) -> io::Result<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle,
    };
    // SAFETY: `BY_HANDLE_FILE_INFORMATION` is a C struct of integers, valid when all zero.
    let mut information = unsafe { std::mem::zeroed() };
    // SAFETY: `file` owns an open handle for the whole call, and `information` is a live local
    // the call may write.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("private path cannot be a reparse point"));
    }
    Ok(information)
}
#[cfg(windows)]
pub(crate) fn open_nofollow(path: &Path, directory: bool) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL,
        WRITE_DAC,
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT
                | if directory {
                    FILE_FLAG_BACKUP_SEMANTICS
                } else {
                    0
                },
        )
        .open(path)?;
    let info = information(&file)?;
    if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
        return Err(io::Error::other("path has the wrong file type"));
    }
    Ok(file)
}
#[cfg(windows)]
fn windows_private_directory(path: &Path) -> io::Result<()> {
    use windows_sys::Win32::{
        Security::SECURITY_ATTRIBUTES, Storage::FileSystem::CreateDirectoryW,
    };
    if !path.exists() {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
            && !parent.exists()
        {
            windows_private_directory(parent)?;
        }
        let descriptor = descriptor()?;
        let security = SECURITY_ATTRIBUTES {
            nLength: crate::units::size_of_u32::<SECURITY_ATTRIBUTES>(),
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let path = wide(path)?;
        // SAFETY: `path` is a NUL-terminated UTF-16 string, and `security` is a live struct whose
        // descriptor `descriptor` keeps alive (and `nLength` is its size) until after the call.
        if unsafe { CreateDirectoryW(path.as_ptr(), &security) } == 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
    }
    let file = open_nofollow(path, true)?;
    protect_handle(&file)
}
#[cfg(windows)]
fn windows_private_file(path: &Path, open: PrivateOpen) -> io::Result<File> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE},
        Security::SECURITY_ATTRIBUTES,
        Storage::FileSystem::{
            CREATE_NEW, CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_DIRECTORY,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_ALWAYS, READ_CONTROL, WRITE_DAC,
        },
    };
    let descriptor = descriptor()?;
    let security = SECURITY_ATTRIBUTES {
        nLength: crate::units::size_of_u32::<SECURITY_ATTRIBUTES>(),
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let path = wide(path)?;
    let access = GENERIC_READ
        | if open == PrivateOpen::Append {
            FILE_APPEND_DATA
        } else {
            GENERIC_WRITE
        }
        | READ_CONTROL
        | WRITE_DAC;
    // SAFETY: `path` is a NUL-terminated UTF-16 string, `security` is a live struct whose
    // descriptor `descriptor` keeps alive until after the call, and the template handle is null.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &security,
            if open == PrivateOpen::CreateNew {
                CREATE_NEW
            } else {
                OPEN_ALWAYS
            },
            FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `handle` was just returned by `CreateFileW` and checked against
    // `INVALID_HANDLE_VALUE`, so it is an open file handle that nothing else owns; the `File`
    // closes it on drop.
    let file = unsafe { File::from_raw_handle(handle) };
    let info = information(&file)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 || info.nNumberOfLinks != 1 {
        return Err(io::Error::other(
            "private file must be regular and have exactly one link",
        ));
    }
    protect_handle(&file)?;
    Ok(file)
}

pub(crate) fn read_regular(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("path must be a regular file"));
        }
        Ok(file)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{
            Foundation::GENERIC_READ,
            Storage::FileSystem::{
                FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
                FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL, WRITE_DAC,
            },
        };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .access_mode(GENERIC_READ | READ_CONTROL | WRITE_DAC)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let info = information(&file)?;
        if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return Err(io::Error::other("path must be a regular file"));
        }
        Ok(file)
    }
}

/// Reads exactly `N` bytes from `reader`: a fixed-size field of a binary format, with no slice to
/// convert and nothing to unwrap. A short input is `ErrorKind::UnexpectedEof`, as with
/// `Read::read_exact`; a `&[u8]` is a reader, so a parser over a byte slice calls
/// `read_array(&mut remaining)` and learns how far it got from the slice that is left.
pub(crate) fn read_array<const N: usize>(reader: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod canonical_tests;
#[cfg(all(test, unix))]
mod direct_io_tests;
#[cfg(all(test, unix))]
mod dirfd_tests;
#[cfg(all(test, windows))]
mod endpoint_tests;
#[cfg(all(test, unix))]
mod named_dir_tests;
#[cfg(test)]
mod new_file_tests;
#[cfg(all(test, unix))]
mod open_tests;
#[cfg(all(test, windows))]
mod private_dacl_tests;
#[cfg(test)]
mod regular_tests;
#[cfg(all(test, windows))]
mod replace_tests;
#[cfg(test)]
mod space_tests;
#[cfg(all(test, unix))]
mod symlink_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod user_dir_tests;
