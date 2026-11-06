//! The one lock policy: a poisoned lock is recovered, never unwrapped.
//!
//! A `Mutex` or `RwLock` is poisoned when a holder panics. The daemon catches panics at its thread
//! boundaries (the lifecycle worker outlives any one job's panic), so a poisoned lock only records
//! that some earlier holder died; the data behind it is still the only copy the daemon has.
//! Unwrapping the poison would turn that one caught panic into a panic in every later caller.
//! `lock_recover`, `read_recover` and `write_recover` hand out the guard either way, and
//! `clippy::disallowed_methods` forbids the std methods everywhere else (rule 2 in
//! `docs/development/style.md`). `Condvar` waits follow the same policy through `CondvarExt`.
//!
//! A caller whose wait has a bound asks for `lock_recover_within`: a `try_lock_recover` loop with
//! a short sleep that gives up when the budget is spent and answers `None`. The caller runs on a
//! blocking thread — it is the bound of a worker that must not stand behind a long lifecycle
//! operation forever, not a wait an async task takes.
//!
//! A holder that panics between two writes can leave the state half updated. A section whose fields
//! must change together therefore computes first and assigns after, so a panic in the computation
//! leaves the old, consistent state behind.

#![allow(clippy::disallowed_methods)] // the one place that may call the std lock methods

use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};
use std::time::{Duration, Instant};

/// How long `lock_recover_within` sleeps between two tries: short enough that the budget is the
/// bound and not this number, and long enough that a giving-up loop is not a spin.
const LOCK_POLL: Duration = Duration::from_millis(2);

/// `Mutex` locking that recovers from poison.
pub(crate) trait LockExt<T> {
    /// Locks, blocking, and returns the guard of a poisoned mutex as if it were healthy.
    fn lock_recover(&self) -> MutexGuard<'_, T>;

    /// Locks without blocking. `None` only when another holder has the lock; a poisoned mutex
    /// that is free is locked and returned.
    fn try_lock_recover(&self) -> Option<MutexGuard<'_, T>>;

    /// Locks within `budget`: the try-lock loop above, on this thread, giving up when the
    /// budget is spent. `None` is the caller's answer for a lock that outlived its bound —
    /// the bound is the caller's, not unbounded.
    fn lock_recover_within(&self, budget: Duration) -> Option<MutexGuard<'_, T>>;
}

impl<T> LockExt<T> for Mutex<T> {
    fn lock_recover(&self) -> MutexGuard<'_, T> {
        match self.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn try_lock_recover(&self) -> Option<MutexGuard<'_, T>> {
        match self.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    fn lock_recover_within(&self, budget: Duration) -> Option<MutexGuard<'_, T>> {
        let Some(deadline) = Instant::now().checked_add(budget) else {
            return self.try_lock_recover();
        };
        loop {
            if let Some(guard) = self.try_lock_recover() {
                return Some(guard);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(LOCK_POLL.min(budget));
        }
    }
}

/// `Condvar` waits that recover from poison: the poison flag outlives `lock_recover`, so a wait on
/// a recovered mutex would otherwise return the error again.
// Its only caller is the dashboard mailbox's test-only `recv_timeout`; drop the `cfg` with the
// first production wait.
#[cfg(test)]
pub(crate) trait CondvarExt {
    /// Waits like `Condvar::wait_timeout` and returns the guard of a poisoned mutex as if it were
    /// healthy.
    fn wait_timeout_recover<'a, T>(
        &self,
        guard: MutexGuard<'a, T>,
        timeout: std::time::Duration,
    ) -> (MutexGuard<'a, T>, std::sync::WaitTimeoutResult);
}

#[cfg(test)]
impl CondvarExt for std::sync::Condvar {
    fn wait_timeout_recover<'a, T>(
        &self,
        guard: MutexGuard<'a, T>,
        timeout: std::time::Duration,
    ) -> (MutexGuard<'a, T>, std::sync::WaitTimeoutResult) {
        match self.wait_timeout(guard, timeout) {
            Ok(waited) => waited,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// `RwLock` locking that recovers from poison.
pub(crate) trait RwLockExt<T> {
    /// Takes a shared lock and returns the guard of a poisoned lock as if it were healthy.
    fn read_recover(&self) -> RwLockReadGuard<'_, T>;

    /// Takes the exclusive lock and returns the guard of a poisoned lock as if it were healthy.
    fn write_recover(&self) -> RwLockWriteGuard<'_, T>;
}

impl<T> RwLockExt<T> for RwLock<T> {
    fn read_recover(&self) -> RwLockReadGuard<'_, T> {
        match self.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn write_recover(&self) -> RwLockWriteGuard<'_, T> {
        match self.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CondvarExt;
    use super::{LockExt, RwLockExt};
    use crate::testkit::{poison, poison_rwlock};
    use std::sync::Condvar;
    use std::sync::{Mutex, RwLock};

    #[test]
    fn lock_recover_returns_the_guard_of_a_poisoned_mutex() {
        let mutex = Mutex::new(7);
        poison(&mutex);
        assert!(mutex.is_poisoned());

        assert_eq!(*mutex.lock_recover(), 7);
        *mutex.lock_recover() = 8;
        assert_eq!(*mutex.lock_recover(), 8);
    }

    #[test]
    fn try_lock_recover_is_none_only_when_contended() {
        let mutex = Mutex::new(1);
        assert_eq!(mutex.try_lock_recover().as_deref(), Some(&1));
        {
            let _held = mutex.lock_recover();
            assert!(mutex.try_lock_recover().is_none(), "contended");
        }
        assert_eq!(mutex.try_lock_recover().as_deref(), Some(&1));

        poison(&mutex);
        assert!(mutex.is_poisoned());
        assert_eq!(
            mutex.try_lock_recover().as_deref(),
            Some(&1),
            "a free poisoned mutex is not contended"
        );
        let _held = mutex.lock_recover();
        assert!(mutex.try_lock_recover().is_none(), "poisoned and contended");
    }

    #[test]
    fn read_recover_and_write_recover_survive_poison() {
        let lock = RwLock::new(String::from("kept"));
        poison_rwlock(&lock);
        assert!(lock.is_poisoned());

        assert_eq!(*lock.read_recover(), "kept");
        lock.write_recover().push_str(" and written");
        let first = lock.read_recover();
        let second = lock.read_recover();
        assert_eq!(*first, "kept and written");
        assert_eq!(*second, "kept and written");
    }

    #[test]
    fn wait_timeout_recover_waits_on_a_poisoned_mutex() {
        let mutex = Mutex::new(7);
        let condvar = Condvar::new();
        poison(&mutex);
        let guard = mutex.lock_recover();
        assert!(mutex.is_poisoned(), "the flag outlives lock_recover");

        let (guard, outcome) =
            condvar.wait_timeout_recover(guard, std::time::Duration::from_millis(1));

        assert!(outcome.timed_out());
        assert_eq!(*guard, 7);
    }
}
