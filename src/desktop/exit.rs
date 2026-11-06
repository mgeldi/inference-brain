//! What a Quit and a Force stop share while one waits for the daemon and the other cuts the wait
//! short.
//!
//! A Quit runs on a thread of its own and waits for a daemon that may be in a stop of minutes
//! (AD-4). The window must be able to press Force stop meanwhile, so the two are calls on the same
//! shared core (`&self`), and this is what they share: the phase (one stop at a time, and a later
//! caller can tell it is over) and the flag the wait reads on every turn of its loop. The wait
//! never blocks on this type, and the Force stop never blocks on the wait beyond the kill it asks
//! for.
//!
//! The deadline of the stop that began is kept here too, for a daemon that is still being started
//! when the stop begins (`idle_start`: `start_daemon`, a restart, the start of a model, the poller's
//! start of the first daemon): it is stopped by the same deadline, or at once if the stop is forced.

use super::error::DesktopError;
use crate::app::daemon_child::DaemonChild;
use crate::sync::LockExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// Nothing has asked for the daemon to stop.
const IDLE: u8 = 0;
/// A quit or a force stop is stopping the daemon.
const STOPPING: u8 = 1;
/// The stop has ended, with the daemon gone or given up on.
const STOPPED: u8 = 2;
/// How often a waiter looks at the phase.
const LOOK: Duration = Duration::from_millis(10);

/// The phase of the one stop a core makes, and whether it was forced.
#[derive(Debug, Default)]
pub(crate) struct Exit {
    phase: AtomicU8,
    forced: AtomicBool,
    /// The deadline of the stop that won `begin`. Taken together with the phase, so a reader that
    /// sees the phase move finds the deadline.
    deadline: Mutex<Option<Instant>>,
}

impl Exit {
    /// Claims the stop, to be finished by `deadline`. `true` for the one caller that gets to carry
    /// it out; a second caller, or one that comes after the stop ended, gets `false`.
    pub(crate) fn begin(&self, deadline: Instant) -> bool {
        let mut slot = self.deadline.lock_recover();
        let won = self
            .phase
            .compare_exchange(IDLE, STOPPING, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        if won {
            *slot = Some(deadline);
        }
        won
    }

    /// The deadline the stop that began was given; now, for a stop that has not begun.
    pub(crate) fn deadline(&self) -> Instant {
        self.deadline.lock_recover().unwrap_or_else(Instant::now)
    }

    /// Marks the stop as ended; every waiter is released.
    pub(crate) fn finish(&self) {
        self.phase.store(STOPPED, Ordering::SeqCst);
    }

    /// Whether a stop has begun, is under way or has ended: the core takes no new daemon then.
    pub(crate) fn begun(&self) -> bool {
        self.phase.load(Ordering::SeqCst) != IDLE
    }

    /// Cuts the wait of a stop that is under way, and tells one that has not begun not to wait.
    pub(crate) fn force(&self) {
        self.forced.store(true, Ordering::SeqCst);
    }

    /// Whether the stop is forced: the deadline of a wait is now.
    pub(crate) fn forced(&self) -> bool {
        self.forced.load(Ordering::SeqCst)
    }

    /// Stops the daemon of a handle that is in no cell: asks it to shut down unless the stop is
    /// forced, and waits for its exit until `end`, or until `started` once forced.
    pub(crate) fn stop_handle(
        &self,
        daemon: DaemonChild,
        started: Instant,
        end: Instant,
    ) -> Result<(), DesktopError> {
        if !self.forced() {
            daemon.ask_shutdown();
        }
        let deadline = || if self.forced() { started } else { end };
        daemon
            .finish(&deadline)
            .map_err(|source| DesktopError::Daemon {
                source: DesktopError::cause(source),
            })
    }

    /// Waits up to `bound` for the stop to end, and says whether it did.
    pub(crate) fn wait_finished(&self, bound: Duration) -> bool {
        let deadline = Instant::now() + bound;
        while self.phase.load(Ordering::SeqCst) != STOPPED {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(LOOK);
        }
        true
    }
}

/// Ends the stop it was made for when it goes out of scope, so a quit that unwinds does not leave
/// a Force stop waiting for an end that is not coming.
pub(crate) struct Stopping<'a>(pub(crate) &'a Exit);

impl Drop for Stopping<'_> {
    fn drop(&mut self) {
        self.0.finish();
    }
}
