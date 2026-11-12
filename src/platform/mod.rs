//! The operating-system boundary: owned processes (`process`), files (`fs`), IPC (`ipc`), the
//! places the socket and the user catalog live (`paths`), signals, executables (`exec`), the GPU
//! (`gpu`), the machine's own facts (`machine`), the host seams the supervisor is composed from
//! (`host`), the time since boot with suspend counted (`boot`), what the desktop session runs at login
//! (`session`), the terminal (`tty`), the process's own standard streams (`stdio`) and the
//! Windows-only wrappers (`windows`). The home of
//! `unsafe` code: the rest of the crate calls these safe wrappers (`docs/development/style.md`,
//! rule 4). It is also the only place that names a `/proc`, `/sys` or `/dev` path or runs a bare
//! `Command` (rule 6).
//!
//! Each API that exists on both systems declares one signature and is implemented per system.

pub(crate) mod boot;
pub(crate) mod exec;
pub(crate) mod fs;
pub(crate) mod gpu;
pub(crate) mod host;
pub(crate) mod ipc;
pub(crate) mod machine;
pub(crate) mod pagefile;
pub(crate) mod paths;
pub(crate) mod process;
pub(crate) mod render;
pub(crate) mod scope;
pub(crate) mod session;
pub(crate) mod signals;
pub(crate) mod stdio;
#[cfg(unix)]
pub(crate) mod tty;
#[cfg(windows)]
pub(crate) mod windows;

pub(crate) fn local_time(seconds: i64) -> Option<libc::tm> {
    let seconds = seconds as libc::time_t;
    // SAFETY: `libc::tm` is a C struct of integers (plus, on unix, a nullable `tm_zone` pointer)
    // for which the all-zero bit pattern is a valid value.
    let mut value: libc::tm = unsafe { std::mem::zeroed() };
    #[cfg(unix)]
    // SAFETY: both pointers come from live locals of the right type, `value` is exclusively
    // borrowed for the call, and `localtime_r` is the reentrant variant: it writes only there.
    let failed = unsafe { libc::localtime_r(&seconds, &mut value) }.is_null();
    #[cfg(windows)]
    // SAFETY: both pointers come from live locals of the right type and `value` is exclusively
    // borrowed for the call; `localtime_s` writes only there and reports failure by its result.
    let failed = unsafe { libc::localtime_s(&mut value, &seconds) } != 0;
    (!failed).then_some(value)
}

pub(crate) fn local_offset(seconds: i64) -> i64 {
    let Some(local) = local_time(seconds) else {
        return 0;
    };
    #[cfg(unix)]
    {
        // `tm_gmtoff` is a 32-bit `c_long` on 32-bit unix targets.
        #[allow(clippy::unnecessary_cast)]
        let offset = local.tm_gmtoff as i64;
        offset
    }
    #[cfg(windows)]
    {
        let seconds = seconds as libc::time_t;
        // SAFETY: `libc::tm` is a C struct of integers for which the all-zero bit pattern is a
        // valid value.
        let mut utc: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers come from live locals of the right type and `utc` is exclusively
        // borrowed for the call; `gmtime_s` writes only there and reports failure by its result.
        if unsafe { libc::gmtime_s(&mut utc, &seconds) } != 0 {
            return 0;
        }
        let days = if local.tm_year > utc.tm_year {
            1
        } else if local.tm_year < utc.tm_year {
            -1
        } else {
            local.tm_yday - utc.tm_yday
        };
        (days as i64 * 24 + (local.tm_hour - utc.tm_hour) as i64) * 3600
            + (local.tm_min - utc.tm_min) as i64 * 60
            + (local.tm_sec - utc.tm_sec) as i64
    }
}
