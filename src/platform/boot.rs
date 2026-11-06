//! The time since the machine booted, with the time it spent asleep counted.
//!
//! `std::time::Instant` is `CLOCK_MONOTONIC` on Linux, which stops while the machine is suspended,
//! while the wall clock goes on; two clocks that disagree by the length of a nap look like a wall
//! clock that jumped. Linux has a clock that counts the nap too, `CLOCK_BOOTTIME`, and Windows
//! keeps the same reading in `GetTickCount64`; that is what is read here. On the other systems
//! there is no such reading in this crate yet, so [`time`] answers with the monotonic time since
//! the first call of the process: a suspend is then a stretch the wall clock covers and this one
//! does not, and callers that compare the two (the energy ledger's clock watch) must treat that
//! as a limit of the platform. Start at [`time`].

use std::time::Duration;

/// The time since boot, suspend included, on Linux and Windows; elsewhere, the monotonic time
/// since the first call. Never goes back.
pub(crate) fn time() -> Duration {
    boot_time().unwrap_or_else(process_age)
}

/// The clock that counts a suspend: `CLOCK_BOOTTIME` on Linux and `GetTickCount64` on Windows.
/// On the remaining systems there is no such clock, and the answer is `None`.
fn boot_time() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    {
        linux_boottime()
    }
    #[cfg(target_os = "windows")]
    {
        Some(windows_boottime())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// `CLOCK_BOOTTIME`, or `None` if the system refuses it.
#[cfg(target_os = "linux")]
fn linux_boottime() -> Option<Duration> {
    // SAFETY: `libc::timespec` is a C struct of two integers, valid when all zero.
    let mut now: libc::timespec = unsafe { std::mem::zeroed() };
    // SAFETY: `now` is a live local that `clock_gettime` writes through the pointer it is given,
    // and the call keeps no pointer to it.
    let failed = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut now) } != 0;
    if failed {
        return None;
    }
    Some(Duration::new(
        u64::try_from(now.tv_sec).ok()?,
        u32::try_from(now.tv_nsec).ok()?,
    ))
}

/// `GetTickCount64`, the millisecond counter that keeps running since boot while the machine
/// sleeps. It takes no argument and cannot fail, so there is no fallback to offer.
#[cfg(target_os = "windows")]
fn windows_boottime() -> Duration {
    // SAFETY: `GetTickCount64` takes no argument, so the call upholds nothing to check; it
    // reads a system counter and returns the value.
    Duration::from_millis(unsafe {
        windows_sys::Win32::System::SystemInformation::GetTickCount64()
    })
}

/// The monotonic time since this function was first called.
fn process_age() -> Duration {
    static FIRST: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    FIRST.get_or_init(std::time::Instant::now).elapsed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_never_goes_back() {
        let first = time();
        let second = time();
        assert!(second >= first, "{first:?} then {second:?}");
    }

    #[test]
    fn the_time_advances_with_the_clock() {
        let before = time();
        let started = std::time::Instant::now();
        crate::testkit::wait_until("the clock to move", crate::testkit::PATIENCE, || {
            started.elapsed() >= Duration::from_millis(20)
        });
        assert!(time() >= before + Duration::from_millis(20));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_it_is_the_boot_clock_and_it_is_at_least_the_monotonic_one() {
        let boot = linux_boottime().expect("CLOCK_BOOTTIME is there");
        // The boot clock has run since boot, naps included: no less than the process has lived.
        assert!(boot >= process_age());
        assert!(time().as_secs() >= boot.as_secs());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn on_windows_it_is_the_boot_counter_and_it_is_at_least_the_monotonic_one() {
        let since_boot = boot_time().expect("GetTickCount64 is there");
        // The counter has run since boot, naps included: no less than the process has lived.
        assert!(since_boot >= process_age());
        assert!(time().as_secs() >= since_boot.as_secs());
    }
}
