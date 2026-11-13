//! A synthetic file of a given size that costs no disk on any platform.

use std::fs::File;
use std::io;

/// Grows `file`, open for writing, to `bytes` without writing them: sparse on Unix as `set_len`
/// makes it, and marked sparse first on Windows, where `set_len` alone takes real clusters.
pub(crate) fn sized(file: &File, bytes: u64) -> io::Result<()> {
    #[cfg(windows)]
    crate::platform::fs::mark_sparse(file)?;
    file.set_len(bytes)
}
