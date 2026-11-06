//! How long the ledger waits for the writer lock of the energy directory, and who may hold it.
//!
//! [`EnergyLedger::open`](super::EnergyLedger::open) does not settle for [`Locked`](super::store::Writer)
//! the moment the claim is held by another daemon (a quick `ib restart`): it waits, through a
//! [`ClaimWaiter`], and only settles when the policy's deadline is reached. The real policy
//! ([`RealClaimWaiter`]) is a deadline of about two seconds of short sleeps; a test installs
//! [`ScriptedClaimWaiter`], which settles either on a stated try (the lock stays held) or by a
//! short real deadline with a pause between the tries (the lock is freed by the test, and a
//! forked child may hold it a moment after), and frees the lock it is holding when the test says
//! so. Start at [`ClaimWaiter::await_claim`].
//!
//! The waiting only paces the claim: the claim itself is always the real
//! [`DayFiles::claim_writer`](super::store::DayFiles::claim_writer), so a test that holds the lock
//! with a file of its own is held for real.

use super::EnergyError;
use super::store::{DayFiles, Writer};
use std::time::{Duration, Instant};

#[cfg(test)]
use crate::sync::LockExt;
#[cfg(test)]
use std::sync::Mutex;

/// How long `open` waits for the writer claim before it settles for `Locked`, in seconds. A
/// quick restart releases the lock within that; a second daemon that keeps it runs memory-only
/// and takes the lock over at a later flush, so this only paces the start.
pub(crate) const CLAIM_WAIT_S: u64 = 2;
/// The pause between two tries of the claim, in milliseconds.
const CLAIM_STEP_MS: u64 = 100;

/// The bounded wait for the writer claim: the policy decides how long a ledger waits.
pub(crate) trait ClaimWaiter: Send + Sync {
    /// The claim after the policy's waiting: `Held` when the ledger may write, `Locked` when the
    /// policy settled on another holder at its deadline.
    fn await_claim(&self, files: &DayFiles) -> Result<Writer, EnergyError>;
}

/// The production policy: a deadline of [`CLAIM_WAIT_S`] seconds of [`CLAIM_STEP_MS`] sleeps, no
/// busy loop.
pub(crate) struct RealClaimWaiter;

impl ClaimWaiter for RealClaimWaiter {
    fn await_claim(&self, files: &DayFiles) -> Result<Writer, EnergyError> {
        let deadline = Instant::now() + Duration::from_secs(CLAIM_WAIT_S);
        loop {
            match files.claim_writer() {
                Ok(Writer::Held(lock)) => return Ok(Writer::Held(lock)),
                Ok(Writer::Locked) if Instant::now() >= deadline => return Ok(Writer::Locked),
                Ok(Writer::Locked) => std::thread::sleep(Duration::from_millis(CLAIM_STEP_MS)),
                Err(error) => return Err(error),
            }
        }
    }
}

/// When the wait of a [`ScriptedClaimWaiter`] settles for `Locked`.
#[cfg(test)]
enum Settle {
    /// After a stated number of tries, without real waiting: the lock stays held.
    Tries(usize),
    /// Until the claim is free, polled as `testkit::wait_for` polls: the hook released the lock,
    /// and a forked child may still hold it (it shares the open file description until its exec).
    Deadline,
}

/// The policy of a test: a stated settling and a hook the test uses to release the lock it
/// holds.
#[cfg(test)]
pub(crate) struct ScriptedClaimWaiter {
    settle: Settle,
    release: Mutex<Box<dyn FnMut(usize) + Send>>,
}

#[cfg(test)]
impl ScriptedClaimWaiter {
    /// The claim stays held for the whole wait: it is retried, then settled for `Locked`.
    pub(crate) fn held_all() -> Self {
        Self {
            settle: Settle::Tries(4),
            release: Mutex::new(Box::new(|_| {})),
        }
    }

    /// The claim stays held until the hook, called before every try with the try's number, frees
    /// the lock; the claim is then retried until it is free (a forked child may hold the lock a
    /// moment after the release).
    pub(crate) fn released_by(release: impl FnMut(usize) + Send + 'static) -> Self {
        Self {
            settle: Settle::Deadline,
            release: Mutex::new(Box::new(release)),
        }
    }
}

#[cfg(test)]
impl ClaimWaiter for ScriptedClaimWaiter {
    fn await_claim(&self, files: &DayFiles) -> Result<Writer, EnergyError> {
        match self.settle {
            Settle::Tries(max) => self.by_tries(files, max),
            Settle::Deadline => self.until_free(files),
        }
    }
}

#[cfg(test)]
impl ScriptedClaimWaiter {
    /// Tries the claim `max` times without real waiting, the hook called before each try; still
    /// locked after the last try settles for `Locked`.
    fn by_tries(&self, files: &DayFiles, max: usize) -> Result<Writer, EnergyError> {
        let mut attempt = 0;
        loop {
            self.release.lock_recover()(attempt);
            match files.claim_writer() {
                Ok(Writer::Locked) if attempt + 1 < max => attempt += 1,
                other => return other,
            }
        }
    }

    /// Tries the claim until it is free, the hook called before each try: the hook released the
    /// lock, and a forked child may still hold it a moment after (it shares the open file
    /// description until its exec). A release that never comes fails the test after `PATIENCE`.
    fn until_free(&self, files: &DayFiles) -> Result<Writer, EnergyError> {
        let mut attempt = 0;
        crate::testkit::wait_for(
            "the writer lock to be free",
            crate::testkit::PATIENCE,
            || {
                self.release.lock_recover()(attempt);
                attempt += 1;
                match files.claim_writer() {
                    Ok(Writer::Locked) => None,
                    other => Some(other),
                }
            },
        )
    }
}
