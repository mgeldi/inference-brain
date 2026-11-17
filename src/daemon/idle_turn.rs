//! The idle turn of the accept loop: what a turn does when no connection is waiting, and the guard
//! that keeps that turn from spinning.
//!
//! A turn that finds nothing waits on the listener for up to `wait` (`platform::ipc::listener_readable`:
//! `poll` on Unix, `WSAPoll` on Windows), so a connection ends the wait at once. A wait that says
//! "readable" while the `accept` after it answers `WouldBlock` is not expected on Unix and is
//! unverified for `WSAPoll`; believed again and again it would be a busy loop on one core. So a turn
//! that follows such a report sleeps `wait` instead of polling: the worst case is the 50 ms latency
//! the loop had before it polled, never a spin. Start at [`IdleTurn::nothing_pending`].
//!
//! Platforms: Unix and Windows alike; the pause is `std::thread::sleep`.

use crate::platform::ipc::{UnixListener, listener_readable};
use std::thread;
use std::time::Duration;

/// How an idle turn waits on the listener: its answer is `true` when something is ready for
/// `accept`. A parameter so that a test can say "readable" without a client.
type Poll = Box<dyn FnMut(&UnixListener, Duration) -> bool + Send>;

/// The state the accept loop keeps from one idle turn to the next.
pub(super) struct IdleTurn {
    /// The longest a turn waits before the loop looks at its flags again.
    wait: Duration,
    poll: Poll,
    /// The last wait said a connection was ready and no `accept` has found one since.
    reported_ready: bool,
}

impl IdleTurn {
    /// A turn that waits on the listener for up to `wait`.
    pub(super) fn new(wait: Duration) -> Self {
        Self::polling_with(wait, listener_readable)
    }

    /// A turn whose wait is `poll`.
    pub(super) fn polling_with(
        wait: Duration,
        poll: impl FnMut(&UnixListener, Duration) -> bool + Send + 'static,
    ) -> Self {
        Self {
            wait,
            poll: Box::new(poll),
            reported_ready: false,
        }
    }

    /// The `accept` of this turn took a connection: the last "readable" was true.
    pub(super) fn accepted(&mut self) {
        self.reported_ready = false;
    }

    /// The `accept` of this turn found nothing. Waits on `listener` for up to `wait`, unless the
    /// last wait already said "readable" and this `accept` found nothing all the same: that wait
    /// is not believed a second time in a row, the turn sleeps `wait` instead.
    pub(super) fn nothing_pending(&mut self, listener: &UnixListener) {
        if std::mem::take(&mut self.reported_ready) {
            thread::sleep(self.wait);
        } else {
            self.reported_ready = (self.poll)(listener, self.wait);
        }
    }
}
