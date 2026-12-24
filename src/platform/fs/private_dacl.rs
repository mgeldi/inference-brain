//! Whether a file or folder already has the private access list this program gives its own places.
//!
//! [`stands_already`] is asked before the list is set. `SetSecurityInfo` on a folder hands an
//! inheritable list down to everything below it, whether or not anything changed: on a data folder
//! with several engines that is some 240,000 files and seconds of one core, at every start and at
//! every small file written there. A folder that has the list has nothing to hand down, since what
//! is made below it inherits the list when it is made. Windows only.

use super::Descriptor;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl,
    PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED,
};

/// Whether the access list of `file` is `wanted`, entry by entry, and protected from what its
/// parent would hand down.
pub(super) fn stands_already(file: &File, wanted: *const ACL) -> io::Result<bool> {
    let mut found = std::ptr::null_mut();
    let mut existing = std::ptr::null_mut();
    // SAFETY: `file` owns an open handle for the whole call; the out-parameters not asked for are
    // null, which the call allows, and `found` and `existing` are live locals. On success `found`
    // points into the descriptor `existing` that the system allocated.
    let code = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut found,
            std::ptr::null_mut(),
            &mut existing,
        )
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code.cast_signed()));
    }
    // `Descriptor` frees what the system allocated, on every way out.
    let existing = Descriptor(existing);
    Ok(!found.is_null() && protected(existing.0) && same_entries(found, wanted))
}

/// Whether the list of `descriptor` takes nothing from its parent.
fn protected(descriptor: PSECURITY_DESCRIPTOR) -> bool {
    let mut control = 0;
    let mut revision = 0;
    // SAFETY: `descriptor` is the live descriptor the caller holds, and both out-parameters are
    // live locals.
    let read = unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) };
    read != 0 && control & SE_DACL_PROTECTED != 0
}

/// Whether two lists hold the same entries in the same order, byte for byte.
fn same_entries(left: *const ACL, right: *const ACL) -> bool {
    // SAFETY: both point to a live access list: `left` into the descriptor the system returned,
    // `right` into the one the caller built.
    let (count, wanted) = unsafe { ((*left).AceCount, (*right).AceCount) };
    count == wanted
        && (0..u32::from(count)).all(|index| {
            let (left, right) = (entry(left, index), entry(right, index));
            left.is_some() && left == right
        })
}

/// The bytes of entry `index` of `list`.
fn entry(list: *const ACL, index: u32) -> Option<Vec<u8>> {
    let mut ace = std::ptr::null_mut();
    // SAFETY: `list` points to a live access list (see `same_entries`), and `ace` is a live local.
    if unsafe { GetAce(list, index, &mut ace) } == 0 || ace.is_null() {
        return None;
    }
    // SAFETY: a successful `GetAce` points at an entry inside the live list, which begins with its
    // header.
    let size = unsafe { (*ace.cast::<ACE_HEADER>()).AceSize };
    // SAFETY: the header's size is the length of the entry, all of it inside the live list, and
    // the bytes are copied before the list goes.
    Some(unsafe { std::slice::from_raw_parts(ace.cast::<u8>(), usize::from(size)) }.to_vec())
}
