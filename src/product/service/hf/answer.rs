//! The body of an API answer, read within a size and a deadline.
//!
//! The blocking client's timeout applies to **each read**, so a host that sends one byte every
//! fifty seconds would hold a reader for as long as it likes. `read_answer` adds the two bounds the
//! client cannot: the whole answer has a deadline (`expired`, asked between reads), and a
//! cancellation is honoured between reads.

use std::io::{self, Read};

/// The bytes asked of the reader in one read.
const STEP_BYTES: usize = 16 * 1024;

/// Why an answer was not read to its end.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Stopped {
    /// More than the limit arrived.
    TooLarge,
    /// The answer did not end within the deadline.
    TooSlow,
    /// The caller asked to stop.
    Cancelled,
    /// The reader failed.
    Failed(io::ErrorKind),
}

/// Everything `reader` yields, as long as it is at most `limit` bytes, `expired` (the deadline) stays
/// false, and `cancelled` stays false.
pub(super) fn read_answer(
    mut reader: impl Read,
    limit: u64,
    expired: impl Fn() -> bool,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>, Stopped> {
    let mut body = Vec::new();
    let mut step = [0u8; STEP_BYTES];
    loop {
        if cancelled() {
            return Err(Stopped::Cancelled);
        }
        if expired() {
            return Err(Stopped::TooSlow);
        }
        let read = reader
            .read(&mut step)
            .map_err(|source| Stopped::Failed(source.kind()))?;
        if read == 0 {
            return Ok(body);
        }
        body.extend_from_slice(&step[..read]);
        if u64::try_from(body.len()).unwrap_or(u64::MAX) > limit {
            return Err(Stopped::TooLarge);
        }
    }
}
