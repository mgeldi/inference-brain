//! A sparse file on Windows. NTFS gives a file grown with `set_len` real clusters unless the file
//! is marked sparse first, so a test's synthetic weights of hundreds of GiB would need that much
//! free disk; marked, the size costs nothing, as `set_len` does on Unix. Test builds only.

use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;

/// `FSCTL_SET_SPARSE`: `CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 49, METHOD_BUFFERED, FILE_SPECIAL_ACCESS)`.
const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;

/// Marks `file`, open for writing, sparse: the ranges a later `set_len` adds take no clusters.
pub(crate) fn mark_sparse(file: &File) -> io::Result<()> {
    use windows_sys::Win32::System::IO::DeviceIoControl;
    let mut returned = 0_u32;
    // SAFETY: the handle is `file`'s, open for the call's whole length; FSCTL_SET_SPARSE takes no
    // input or output buffer, and `returned` outlives the synchronous call.
    let done = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if done == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
