//! A test seam for the user id the process acts as. A directory that "another user" made cannot
//! be built without a second account, but the same directory seen by a process that claims a
//! different user id is exactly that: the owner check then runs on a real directory, a real
//! descriptor and a real `fstat`.
//!
//! The id holds for the calling thread until the guard drops; nothing else is changed (the real
//! `geteuid` is still the user the files are created as).

use std::cell::Cell;

thread_local! {
    static UID: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The id a test named, if any.
pub(super) fn current() -> Option<u32> {
    UID.with(Cell::get)
}

/// Restores the real user id when dropped.
pub(crate) struct UidGuard;

impl Drop for UidGuard {
    fn drop(&mut self) {
        UID.with(|uid| uid.set(None));
    }
}

/// Makes `effective_uid` answer `uid` on this thread until the guard drops.
pub(crate) fn use_effective_uid(uid: u32) -> UidGuard {
    UID.with(|slot| slot.set(Some(uid)));
    UidGuard
}
