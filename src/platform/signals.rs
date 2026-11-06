//! Process-wide signal and console-control setup for the daemon, the CLI and the tray app.

use std::sync::atomic::{AtomicBool, Ordering};

/// Why the process-wide setup failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SignalError {
    #[cfg(unix)]
    #[error("install handler for signal {signal}: {source}")]
    InstallHandler {
        signal: libc::c_int,
        #[source]
        source: std::io::Error,
    },
    #[cfg(windows)]
    #[error("install console shutdown handler: {0}")]
    InstallConsoleHandler(#[source] std::io::Error),
    #[cfg(unix)]
    #[error("setrlimit RLIMIT_CORE: {0}")]
    CoreDumpLimit(#[source] std::io::Error),
}

/// Set asynchronously from the signal handler; only signal-safe operations
/// (an atomic store) are allowed there.
pub(crate) static SHUTDOWN: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_shutdown_signal(_signal: libc::c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
pub(crate) fn install_shutdown_handlers() -> Result<(), SignalError> {
    let handler = handle_shutdown_signal as extern "C" fn(libc::c_int);
    for signal in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: `handler` is an `extern "C" fn(c_int)` that lives for the whole process and
        // does one atomic store, which is async-signal-safe; `signal` is a valid number
        // (SIGTERM or SIGINT), so installing it cannot fault, only fail with `SIG_ERR`.
        let result = unsafe { libc::signal(signal, handler as libc::sighandler_t) };
        if result == libc::SIG_ERR {
            return Err(SignalError::InstallHandler {
                signal,
                source: std::io::Error::last_os_error(),
            });
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn install_shutdown_handlers() -> Result<(), SignalError> {
    // A safe `fn` coerces to the `unsafe extern "system" fn` the API wants; the body does one
    // atomic store, which is safe in a console-control thread.
    extern "system" fn handler(event: u32) -> i32 {
        use windows_sys::Win32::System::Console::{
            CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT,
            CTRL_SHUTDOWN_EVENT,
        };
        if [
            CTRL_C_EVENT,
            CTRL_BREAK_EVENT,
            CTRL_CLOSE_EVENT,
            CTRL_LOGOFF_EVENT,
            CTRL_SHUTDOWN_EVENT,
        ]
        .contains(&event)
        {
            SHUTDOWN.store(true, Ordering::SeqCst);
            1
        } else {
            0
        }
    }
    // SAFETY: `handler` is a function item, valid for the whole process, with the signature
    // `PHANDLER_ROUTINE` names; `1` adds it, so no pointer other than the routine is passed.
    if unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(handler), 1) } == 0
    {
        Err(SignalError::InstallConsoleHandler(
            std::io::Error::last_os_error(),
        ))
    } else {
        Ok(())
    }
}

#[cfg(unix)]
pub(crate) fn disable_core_dumps() -> Result<(), SignalError> {
    let limit = libc::rlimit {
        rlim_cur: 0 as libc::rlim_t,
        rlim_max: 0 as libc::rlim_t,
    };
    // SAFETY: `limit` is a live, fully initialised `rlimit` read for the duration of the call;
    // `RLIMIT_CORE` is a valid resource and lowering both limits to 0 needs no privilege.
    let result = unsafe { libc::setrlimit(libc::RLIMIT_CORE, &limit) };
    if result == 0 {
        Ok(())
    } else {
        Err(SignalError::CoreDumpLimit(std::io::Error::last_os_error()))
    }
}

#[cfg(windows)]
pub(crate) fn disable_core_dumps() -> Result<(), SignalError> {
    Ok(())
}

#[cfg(windows)]
pub(crate) fn restore_default_sigpipe() {}

#[cfg(unix)]
pub(crate) fn restore_default_sigpipe() {
    // SAFETY: `SIG_DFL` installs no handler, so nothing of ours is left to run on a signal; the
    // previous disposition it returns is not used.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let io = || std::io::Error::other("denied");
        assert_eq!(
            SignalError::InstallHandler {
                signal: libc::SIGTERM,
                source: io()
            }
            .to_string(),
            "install handler for signal 15: denied"
        );
        assert_eq!(
            SignalError::CoreDumpLimit(io()).to_string(),
            "setrlimit RLIMIT_CORE: denied"
        );
    }

    #[test]
    fn shutdown_signal_handler_sets_flag() {
        install_shutdown_handlers().unwrap();
        // SAFETY: the handler installed above catches SIGTERM, so raising it on this thread only
        // sets the flag and does not end the test process.
        unsafe { libc::raise(libc::SIGTERM) };

        assert!(SHUTDOWN.load(Ordering::SeqCst));
        // Reset so a daemon test running afterwards is unaffected.
        SHUTDOWN.store(false, Ordering::SeqCst);
    }
}
