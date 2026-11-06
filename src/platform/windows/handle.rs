//! A kernel handle (a process, a thread, a job, a snapshot, a token) that closes itself.
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};

/// An open kernel handle that this value alone owns and closes, once, when it is dropped. The
/// handle is never duplicated or inherited; a borrowed one (the handle inside a `Child` or a
/// `File`) is not an `OwnedHandle`.
#[derive(Debug)]
pub(crate) struct OwnedHandle(HANDLE);

impl OwnedHandle {
    /// Takes ownership of what a creating call returned. `None` for the two values those calls use
    /// for failure, null and `INVALID_HANDLE_VALUE`; nothing is open then, and the call's error
    /// code is untouched, so the caller can still read it.
    ///
    /// # Safety
    ///
    /// Unless it is null or `INVALID_HANDLE_VALUE`, `handle` must be an open kernel handle that
    /// nothing else closes.
    pub(crate) unsafe fn from_raw(handle: HANDLE) -> Option<Self> {
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }

    /// The handle, for a call that only uses it; it stays open as long as `self` does.
    pub(crate) fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `from_raw` accepted only an open handle that nothing else closes, and `self`
        // is the sole owner, so this closes it exactly once. A failing close leaves nothing to
        // do, so its status is not looked at.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

// SAFETY: a kernel handle is an index into the process's handle table, not a pointer to memory
// this program owns: no Rust data is reachable through it. The kernel serialises operations on
// the object it names, and `CloseHandle` may run on any thread, so moving the owner between
// threads is sound. It is not `Sync`: a shared `&OwnedHandle` is never handed to another thread
// here.
unsafe impl Send for OwnedHandle {}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

    /// A new, signalled event.
    fn signalled_event() -> OwnedHandle {
        // SAFETY: all arguments are null or zero (no security attributes, auto-reset, unsignalled,
        // unnamed), so the call takes no pointers; the handle it returns is new and is adopted
        // here by its only owner.
        let event = unsafe {
            OwnedHandle::from_raw(CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()))
        };
        let event = event.expect("create an event");
        // SAFETY: `event` is an open event handle.
        assert_ne!(unsafe { SetEvent(event.as_raw()) }, 0);
        event
    }

    #[test]
    fn the_two_failure_values_are_no_handle() {
        // SAFETY: null is a value `from_raw` refuses, so nothing is adopted or closed.
        let null = unsafe { OwnedHandle::from_raw(std::ptr::null_mut()) };
        // SAFETY: `INVALID_HANDLE_VALUE` is a value `from_raw` refuses, so nothing is adopted or
        // closed.
        let invalid = unsafe { OwnedHandle::from_raw(INVALID_HANDLE_VALUE) };

        assert!(null.is_none());
        assert!(invalid.is_none());
    }

    #[test]
    fn an_owned_handle_moves_to_another_thread_and_stays_usable_there() {
        let event = signalled_event();

        let waited = std::thread::spawn(move || {
            // SAFETY: `event` is an open event handle owned by this thread now; a zero timeout
            // makes the call a poll.
            unsafe { WaitForSingleObject(event.as_raw(), 0) }
        })
        .join()
        .unwrap();

        assert_eq!(waited, 0, "the signalled event satisfies the wait");
    }
}
