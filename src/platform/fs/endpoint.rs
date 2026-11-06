//! Whether a path is a Windows `AF_UNIX` socket endpoint.
//!
//! Windows has no socket file type. A bound `AF_UNIX` socket is a file that carries the reparse
//! tag `IO_REPARSE_TAG_AF_UNIX`, so a stale one can be told from any other file, link or junction
//! before it is removed.
use std::fs::{Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FileAttributeTagInfo,
    GetFileInformationByHandleEx,
};

/// The reparse tag of an `AF_UNIX` socket endpoint.
const IO_REPARSE_TAG_AF_UNIX: u32 = 0x8000_0023;

/// Whether `path`, which `metadata` describes (read without following a link), is an `AF_UNIX`
/// socket endpoint. A file without the reparse attribute is not one and is not opened. An error is
/// that the path could not be opened to read its tag; a tag that cannot be read says "no".
pub(crate) fn is_unix_socket_endpoint(path: &Path, metadata: &Metadata) -> io::Result<bool> {
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok(false);
    }
    // Opened as the reparse point itself, never what it points at.
    let endpoint = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: `endpoint` keeps the handle open for the whole call, and `tag` is a live
    // `FILE_ATTRIBUTE_TAG_INFO` whose size is the one passed.
    let read = unsafe {
        GetFileInformationByHandleEx(
            endpoint.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut tag).cast(),
            crate::units::size_of_u32::<FILE_ATTRIBUTE_TAG_INFO>(),
        )
    };
    Ok(read != 0 && tag.ReparseTag == IO_REPARSE_TAG_AF_UNIX)
}
