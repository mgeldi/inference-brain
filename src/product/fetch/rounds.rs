//! The rounds of one transfer: ask for the body from where the partial ends, judge the answer,
//! copy it, and ask again when the connection drops.
//!
//! # Rounds
//!
//! A read that fails — the peer drops the connection, a silence past the source's idle timeout —
//! closes the round at the byte it reached, and the next round asks for the rest with
//! `Range: bytes=N-`. A `206` whose range starts where the partial ends continues it; a plain
//! `200`, or a `416`, starts the file over. A partial that is already as long as the file needs no
//! round at all, and one that is longer is cut back to nothing: the digest of the whole file, which
//! the caller takes, decides either way.
//!
//! A round that moved the partial **past the furthest
//! byte it had reached** does not count against the transfer (a server that ignores `Range` and
//! sends the file again from its first byte earns nothing by it).
//! [`Policy::max_idle_rounds`] rounds **in a row** that moved nothing end it, and so does a job that
//! has taken [`Policy::max_rounds`] rounds in all. Between two rounds the transfer waits: a round
//! that moved is followed by [`Policy::retry_pause`], and every round that moved nothing doubles
//! the wait. A cancellation ends the wait, and is looked for before every round and before every
//! chunk of a body.
//!
//! # The size and the version
//!
//! What the transfer knows of the file is `answer::Known`: its size (the one the caller states, else
//! the one the first answer states) and, under [`Versioning::ByValidator`], the validator the server
//! named its version with. A resume asks for the rest of **that** version (`If-Range`), an answer
//! for another one empties the partial and asks again, and a partial nobody vouches for starts
//! over: two versions of a file are never spliced. Whatever is announced or arrives above
//! [`Rules::max_bytes`] ends the transfer, before the bytes are written when the head says so.
//! Start at [`run`].

use super::answer::{Known, Verdict, Versioning, judge};
use super::error::{FetchError, Stop};
use super::part::Part;
use super::source::{Opening, Resume, Setback, Source};
use crate::human;
use crate::product::Cancelled;
use crate::product::jobs::JobHandle;
use crate::product::types::JobStage;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

/// The bytes of one read of the body. The progress report is per read, so this is also how often
/// the window hears about it, and how often a cancellation is looked for.
pub(in crate::product) const CHUNK_BYTES: usize = 128 * 1024;

/// How often a wait between two rounds looks at the job's cancellation.
const PAUSE_STEP: Duration = Duration::from_millis(50);

/// The most doublings of the wait between two rounds.
const MAX_DOUBLINGS: usize = 5;

/// How many rounds in a row may move nothing before a transfer of a package or a model is given
/// up on.
const PATIENT_IDLE_ROUNDS: usize = 4;

/// How many rounds one job of that kind may take in all, whatever they moved.
const PATIENT_ROUNDS: usize = 256;

/// How patient a transfer is.
#[derive(Clone, Copy, Debug)]
pub(in crate::product) struct Policy {
    /// The pause before the second round; each round that moved nothing doubles it.
    pub(in crate::product) retry_pause: Duration,
    /// How many rounds in a row may move nothing before the transfer is given up on.
    pub(in crate::product) max_idle_rounds: usize,
    /// How many rounds one job may take in all.
    pub(in crate::product) max_rounds: usize,
}

impl Policy {
    /// The patience of a transfer of a package or a model: four idle rounds, 256 in all.
    pub(in crate::product) const fn patient(retry_pause: Duration) -> Self {
        Self {
            retry_pause,
            max_idle_rounds: PATIENT_IDLE_ROUNDS,
            max_rounds: PATIENT_ROUNDS,
        }
    }

    /// The wait after a round, `idle` rounds in a row having moved nothing.
    pub(in crate::product) fn delay(&self, idle: usize) -> Duration {
        self.retry_pause
            .saturating_mul(1u32 << idle.min(MAX_DOUBLINGS))
    }
}

/// What a transfer must come to.
#[derive(Clone, Copy, Debug)]
pub(in crate::product) struct Rules {
    /// The size the file has, when the caller knows it (a hub listing). `None` learns it from the
    /// first answer, and takes the file to end where the body does when no answer states it.
    pub(in crate::product) total: Option<u64>,
    /// The most bytes the file may have.
    pub(in crate::product) max_bytes: u64,
    pub(in crate::product) policy: Policy,
    /// How a partial is known to belong to the file the server serves.
    pub(in crate::product) versioning: Versioning,
}

/// How a round ended without the whole file: a round to retry, or the end of the transfer.
enum Halt<E> {
    Retry(Setback),
    Stop(Stop<E>),
}

impl<E> From<FetchError> for Halt<E> {
    fn from(error: FetchError) -> Self {
        Self::Stop(Stop::Fetch(error))
    }
}

impl<E> From<std::io::Error> for Halt<E> {
    fn from(error: std::io::Error) -> Self {
        Self::Stop(Stop::from(error))
    }
}

impl<E> From<Cancelled> for Halt<E> {
    fn from(cancelled: Cancelled) -> Self {
        Self::Stop(Stop::from(cancelled))
    }
}

impl<E> From<Stop<E>> for Halt<E> {
    fn from(stop: Stop<E>) -> Self {
        Self::Stop(stop)
    }
}

/// The whole transfer: the rounds, the progress, the cancellation. On success the partial holds
/// the whole file, and the number of bytes it holds is returned; the caller decides what becomes
/// of the partial when this fails.
pub(in crate::product) fn run<S: Source>(
    source: &S,
    part: &mut Part,
    rules: &Rules,
    job: &JobHandle,
) -> Result<u64, Stop<S::Error>> {
    let mut known = Known::new(rules)?;
    known.restore(part)?;
    let mut furthest = part.len()?;
    let mut idle = 0usize;
    let mut last = Setback::Dropped;
    for _ in 0..rules.policy.max_rounds {
        job.check_cancelled()?;
        let from = settle(part, &known)?;
        if known.total() == Some(from) {
            return Ok(from);
        }
        source.before_round(from).map_err(Stop::Source)?;
        match round(source, part, from, &mut known, job) {
            Ok(written) => return Ok(written),
            Err(Halt::Stop(stop)) => return Err(stop),
            Err(Halt::Retry(setback)) => last = setback,
        }
        if known.take_renewed() {
            furthest = 0;
        }
        let reached = part.len()?;
        idle = if reached > furthest { 0 } else { idle + 1 };
        furthest = furthest.max(reached);
        if idle >= rules.policy.max_idle_rounds {
            return Err(Stop::Fetch(given_up(last, idle)));
        }
        pause(job, &rules.policy, idle)?;
    }
    Err(Stop::Fetch(given_up(last, rules.policy.max_rounds)))
}

/// The refusal of a transfer that gave up after `attempts` rounds, worded by the last setback.
fn given_up(last: Setback, attempts: usize) -> FetchError {
    match last {
        Setback::Stalled => FetchError::Stalled { attempts },
        Setback::Dropped => FetchError::Interrupted { attempts },
        Setback::Unreachable(reach) => FetchError::Unreachable { reach, attempts },
    }
}

/// Where the next round starts. A partial longer than the file, or than the limit, is not a prefix
/// of it, and a partial nobody vouches for is not the file's: both are emptied.
fn settle(part: &mut Part, known: &Known) -> Result<u64, FetchError> {
    let length = part.len()?;
    if length > known.ceiling() || (length > 0 && !known.vouched()) {
        part.restart()?;
        return Ok(0);
    }
    Ok(length)
}

/// The wait before the next round, in steps that look at the cancellation.
fn pause(job: &JobHandle, policy: &Policy, idle: usize) -> Result<(), FetchError> {
    let until = Instant::now() + policy.delay(idle);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        job.check_cancelled()?;
        std::thread::sleep(PAUSE_STEP.min(left));
    }
    Ok(())
}

/// One round: ask for the body from where the partial ends, judge the answer, copy it.
fn round<S: Source>(
    source: &S,
    part: &mut Part,
    from: u64,
    known: &mut Known,
    job: &JobHandle,
) -> Result<u64, Halt<S::Error>> {
    let resume = (from > 0).then(|| Resume {
        from,
        validator: known.validator(),
    });
    let mut answer = match source.open(resume) {
        Ok(answer) => answer,
        Err(Opening::Retry(setback)) => return Err(Halt::Retry(setback)),
        Err(Opening::RangeRefused) => {
            // The partial is not a prefix of the file: the file starts over.
            part.restart()?;
            return Err(Halt::Retry(Setback::Dropped));
        }
        Err(Opening::Failed(stop)) => return Err(Halt::Stop(stop)),
    };
    let start = match judge(&answer, from, known, part)? {
        Verdict::Copy(start) => start,
        Verdict::Again => return Err(Halt::Retry(Setback::Dropped)),
    };
    known.persist(part)?;
    part.seek(start)?;
    copy_body(&mut answer, part, start, known, job)
}

/// Copy the body of a round into the partial, reporting every read on the job.
fn copy_body<E>(
    answer: &mut reqwest::blocking::Response,
    part: &mut Part,
    mut written: u64,
    known: &Known,
    job: &JobHandle,
) -> Result<u64, Halt<E>> {
    let mut buffer = [0u8; CHUNK_BYTES];
    loop {
        job.check_cancelled()?;
        let read = match answer.read(&mut buffer) {
            Ok(read) => read,
            // The connection ended in the middle of the body: the next round asks for the rest.
            Err(error) => return Err(Halt::Retry(setback_of(&error))),
        };
        if read == 0 {
            return ended(part, written, known);
        }
        written = known.grow(written, read)?;
        part.file().write_all(&buffer[..read])?;
        job.progress(
            JobStage::Downloading,
            written,
            known.total(),
            format!("Downloaded {}", human::bytes(written)),
        );
    }
}

/// Why a read of a body failed: a silence past the idle timeout, or a connection that ended.
fn setback_of(error: &std::io::Error) -> Setback {
    let timed_out = error.kind() == std::io::ErrorKind::TimedOut
        || error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<reqwest::Error>())
            .is_some_and(reqwest::Error::is_timeout);
    if timed_out {
        Setback::Stalled
    } else {
        Setback::Dropped
    }
}

/// The body is over. Fewer bytes than the file has means a transfer that stopped early: it is the
/// next round's job to ask for what is missing.
fn ended<E>(part: &mut Part, written: u64, known: &Known) -> Result<u64, Halt<E>> {
    part.file().sync_all()?;
    if known.total().is_some_and(|total| written < total) {
        return Err(Halt::Retry(Setback::Dropped));
    }
    Ok(written)
}
