//! Waiting for something another thread or process does, without a guessed sleep.
//!
//! This file depends on `std` only, so integration tests may include it with
//! `#[path = "../src/testkit/wait.rs"]`.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long a test waits for an event that is expected to happen. It is a ceiling, not a
/// budget: `wait_until` returns the moment the condition holds, so a generous value costs
/// nothing on a passing run and keeps a loaded machine from failing a correct test. 30 s,
/// because the gate runs at `nice 19` / idle I/O next to builds: a freshly spawned shell script
/// has been seen to need more than 10 s to write its first line.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

const POLL: Duration = Duration::from_millis(5);

/// Polls `condition` every 5 ms until it holds. Panics with
/// `timed out after {timeout:?} waiting for {what}` when it still does not after `timeout`;
/// the condition is evaluated one last time after the final pause, so a condition that
/// becomes true just before the deadline is never missed.
pub(crate) fn wait_until(what: &str, timeout: Duration, mut condition: impl FnMut() -> bool) {
    wait_for(what, timeout, || condition().then_some(()));
}

/// Like `wait_until`, for a wait whose result is the thing waited for: polls `probe` every
/// 5 ms until it returns `Some(value)` and returns that value. The panic on timeout is the
/// same, `timed out after {timeout:?} waiting for {what}`.
pub(crate) fn wait_for<T>(
    what: &str,
    timeout: Duration,
    mut probe: impl FnMut() -> Option<T>,
) -> T {
    poll(what, timeout, || probe().ok_or(None))
}

/// Like `wait_for`, for a state that is worth reading when the wait fails: `probe` returns
/// `Ok(value)` when done and `Err(description)` of what it saw otherwise, such as the status text
/// or the last log line. The panic on timeout is `timed out after {timeout:?} waiting for
/// {what}; last observed: {description}` with the description of the last probe, so a test needs
/// no `catch_unwind` to say why it gave up.
pub(crate) fn wait_for_describing<T>(
    what: &str,
    timeout: Duration,
    mut probe: impl FnMut() -> Result<T, String>,
) -> T {
    poll(what, timeout, || probe().map_err(Some))
}

fn poll<T>(
    what: &str,
    timeout: Duration,
    mut probe: impl FnMut() -> Result<T, Option<String>>,
) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        let last_observed = match probe() {
            Ok(value) => return value,
            Err(description) => description,
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            match last_observed {
                Some(seen) => {
                    panic!("timed out after {timeout:?} waiting for {what}; last observed: {seen}")
                }
                None => panic!("timed out after {timeout:?} waiting for {what}"),
            }
        }
        std::thread::sleep(POLL.min(remaining));
    }
}

/// Waits up to `PATIENCE` for the file at `path` to exist and contain `needle`.
pub(crate) fn wait_for_file_contains(path: &Path, needle: &str) {
    wait_until(
        &format!("{needle:?} in {}", path.display()),
        PATIENCE,
        || fs::read_to_string(path).is_ok_and(|text| text.contains(needle)),
    );
}
