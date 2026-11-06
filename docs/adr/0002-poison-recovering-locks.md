# 0002. Poison-recovering locks

Status: Accepted

## Context

A `std::sync::Mutex` or `RwLock` is poisoned when a thread panics while holding
it, and `lock()` then returns an error. The daemon catches panics at its thread
boundaries: the lifecycle worker wraps each job in `catch_unwind` and outlives
the panic. A poisoned lock therefore only records that an earlier holder died;
the data behind it is still the only copy the daemon has. Calling `.unwrap()` on
the lock turns that one caught panic into a panic in every later caller.

## Decision

Every lock is taken through `sync::LockExt` and `sync::RwLockExt`:
`lock_recover`, `try_lock_recover`, `read_recover` and `write_recover` return the
guard whether or not the lock is poisoned. `try_lock_recover` returns `None` only
when another holder has the lock. Condition-variable waits follow the same policy
through `CondvarExt`.

The std methods are forbidden by `clippy::disallowed_methods`, listed in
`clippy.toml` (`Mutex::lock` and `try_lock`, `RwLock::read`, `write`, `try_read`
and `try_write`, the `Condvar` waits). The lint is `deny` crate-wide and tests are
included. `sync.rs` holds the one `allow`. `clippy::significant_drop_in_scrutinee`
is `deny` too: a guard is never a temporary in a `match` or `if let` head; bind
the result first.

A section that writes several fields computes first and assigns after, so a
panic in the computation leaves the old, consistent state. A module that owns
more than one lock documents their order in a `//!` paragraph, outermost first.

## Consequences

- One caught panic stays one caught panic. The worker records it, the status
  document reports `degraded` with the panic count and the last message, and
  later commands still run.
- A panic is still a defect. Recovery keeps the daemon serving; it does not hide
  the fault.
- A holder that panics between two writes can leave the state half updated. The
  compute-first rule limits that, and review looks for it.
- The poison flag stays set on the lock; the recover methods ignore it.

The lock order and the one lock held across slow work are in [Threading and
locking](../architecture.md#threading-and-locking).
