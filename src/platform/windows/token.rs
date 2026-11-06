//! The user the current process runs as: the SID of its token.
use super::OwnedHandle;
use std::io;
use windows_sys::Win32::{
    Security::{GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser},
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

/// The `TOKEN_USER` record of the current process's token, held in the buffer the system
/// filled for it. The SID it names lives inside that buffer.
pub(crate) struct CurrentUser {
    /// `u64` units give the 8-byte alignment `TOKEN_USER` needs.
    buffer: Vec<u64>,
}

impl CurrentUser {
    /// Reads the user of this process's token.
    pub(crate) fn query() -> io::Result<Self> {
        let mut raw = std::ptr::null_mut();
        // SAFETY: `GetCurrentProcess` returns the pseudo-handle of this process, which needs no
        // closing; `raw` is a live local that the call overwrites with a new token handle on
        // success.
        let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) };
        let token = if opened == 0 {
            None
        } else {
            // SAFETY: the call succeeded, so `raw` is a new token handle that nothing else owns.
            unsafe { OwnedHandle::from_raw(raw) }
        };
        let Some(token) = token else {
            return Err(io::Error::last_os_error());
        };
        let mut length = 0;
        // SAFETY: `token` is open with the `TOKEN_QUERY` right; a null buffer of size 0 only asks
        // for the size needed, which the call writes to the live local `length`.
        unsafe {
            GetTokenInformation(
                token.as_raw(),
                TokenUser,
                std::ptr::null_mut(),
                0,
                &mut length,
            );
        }
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        // SAFETY: `buffer` is 8-aligned and holds at least `length` bytes, which is the size
        // passed; `length` is a live local the call overwrites with the size written.
        let result = unsafe {
            GetTokenInformation(
                token.as_raw(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                length,
                &mut length,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { buffer })
    }

    /// The user's SID. It points into `self` and is valid only while `self` is alive.
    pub(crate) fn sid(&self) -> PSID {
        // SAFETY: `query` built `self` only after `GetTokenInformation` succeeded, so the start
        // of `buffer` holds a `TOKEN_USER`; `buffer` is 8-aligned, which its alignment needs, and
        // outlives the reference.
        let user = unsafe { &*self.buffer.as_ptr().cast::<TOKEN_USER>() };
        user.User.Sid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::{GetLengthSid, IsValidSid};

    #[test]
    fn the_current_user_has_a_valid_sid_that_stays_inside_the_record() {
        let user = CurrentUser::query().expect("the process token has a user");
        let sid = user.sid();
        // SAFETY: `sid` points into `user`, which is alive for both calls.
        let (valid, length) = unsafe { (IsValidSid(sid), GetLengthSid(sid) as usize) };
        assert_ne!(valid, 0);
        let start = user.buffer.as_ptr() as usize;
        let end = start + user.buffer.len() * 8;
        assert!((start..end).contains(&(sid as usize)));
        assert!(sid as usize + length <= end);
    }
}
