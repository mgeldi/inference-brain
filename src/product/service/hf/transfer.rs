//! The hub's side of a transfer: the rounds themselves are `product::fetch::run`, which the
//! archive installer shares; this module supplies what only the hub client knows.
//!
//! - **Where the bytes come from.** [`Source::open`] goes through `Hub::open_stream`, the one door
//!   to the hub: the guard, the token that stays at the hub's own origin, every redirect hop
//!   judged. A refusal keeps its own words ([`HfError`]); a dropped connection and a hub that is busy
//!   (`429`, `5xx`) are a round to try again; a `416` to a resume says the partial is not a prefix of the file.
//! - **The disk.** Before every round the filesystem that holds the partial is asked for its free
//!   space. The rest of the file, [`SPACE_MARGIN_BYTES`] **and** the bytes the other downloads of
//!   this service expect to write must fit, or the transfer is refused in words, before the first
//!   byte: filling a disk to zero would fail the daemon's state files, the prompt cache and every
//!   other program with it. Two files that each fit the disk do not both fit it, so a download
//!   states what it still means to write and a second one counts it (`claim`).
//! - **The words.** What the engine refuses with ([`FetchError`]) becomes an [`HfError`] the window
//!   shows as it stands.
//!
//! The patience is the engine's: [`Policy::patient`] with the endpoint's pause (2 s after a round
//! that moved, doubling after every round that moved nothing, four idle rounds in a row ending the
//! transfer, 256 rounds in all). Start at `transfer`.

use super::HfError;
use super::claim::Part;
use super::download::{Plan, SPACE_MARGIN_BYTES, name_of};
use crate::product::ProductError;
use crate::product::fetch::{
    self, FetchError, Opening, Policy, Resume, Rules, Setback, Source, Stop, Versioning,
};
use std::path::PathBuf;

// The parser of `Content-Range` lives with the rounds that read it; the tests of the hub client
// still reach it by this name.
#[cfg(test)]
pub(super) use crate::product::fetch::{Span, parse_content_range};

/// The whole transfer: the rounds, the progress, the cancellation. On success the partial holds
/// the whole file, and the number of bytes it holds is returned; the caller decides what becomes
/// of the partial when this fails.
pub(super) fn transfer(plan: &Plan<'_>, part: &mut Part) -> Result<u64, ProductError> {
    let source = HubFile {
        plan,
        folder: part
            .path()
            .parent()
            .unwrap_or_else(|| part.path())
            .to_owned(),
    };
    let rules = Rules {
        total: Some(plan.total),
        max_bytes: plan.total,
        policy: Policy::patient(plan.hub.endpoint().retry_pause),
        versioning: Versioning::ByName,
    };
    fetch::run(&source, part, &rules, plan.job).map_err(|stop| match stop {
        Stop::Source(error) => error,
        Stop::Fetch(error) => words_of(plan, part, error),
    })
}

/// The file at the hub, as the rounds of a transfer ask for it.
struct HubFile<'a> {
    plan: &'a Plan<'a>,
    /// The folder that holds the partial: the filesystem whose room is asked.
    folder: PathBuf,
}

impl Source for HubFile<'_> {
    type Error = ProductError;

    fn open(
        &self,
        resume: Option<Resume<'_>>,
    ) -> Result<reqwest::blocking::Response, Opening<ProductError>> {
        let plan = self.plan;
        // The version is named by the partial's own file name (it holds the published SHA-256), so
        // the validator of the engine is not asked for.
        let from = resume.map(|resume| resume.from);
        let url = plan
            .names
            .url(plan.hub.endpoint(), &plan.revision)
            .map_err(refused)?;
        plan.hub
            .open_stream(&url, from)
            .map_err(|error| match error {
                HfError::Cancelled(cancelled) => Opening::fail(FetchError::Cancelled(cancelled)),
                HfError::Status { status: 416, .. } if from.is_some() => Opening::RangeRefused,
                // A hub that is busy or limits the rate says so with a status and answers later.
                HfError::Unreachable { .. }
                | HfError::Status {
                    status: 429 | 500..=599,
                    ..
                } => Opening::Retry(Setback::Dropped),
                other => refused(other),
            })
    }

    /// Refuses a round whose bytes, the reserve and the bytes the **other** running downloads of
    /// this service expect to write do not fit the disk that holds the partial. This download
    /// states its own rest first, so a download that starts while another one is running sees the
    /// bytes that are on their way.
    fn before_round(&self, from: u64) -> Result<(), ProductError> {
        let plan = self.plan;
        let rest = plan.total.saturating_sub(from);
        plan.claim.expect(rest);
        let pending = plan.claim.reserved();
        let free = plan.hub.endpoint().free_space(&self.folder)?;
        let needs = rest
            .saturating_add(SPACE_MARGIN_BYTES)
            .saturating_add(pending);
        if free >= needs {
            return Ok(());
        }
        Err(ProductError::from(HfError::NotEnoughSpace {
            file: plan.file.to_owned(),
            rest,
            reserve: SPACE_MARGIN_BYTES,
            pending,
            free,
        }))
    }
}

/// A refusal of the hub that ends the transfer, in its own words.
fn refused(error: HfError) -> Opening<ProductError> {
    Opening::Failed(Stop::Source(ProductError::from(error)))
}

/// The words of a refusal of the engine: a cancellation stays one, a transfer that gave up keeps
/// its partial and says so, and a size that is not the published one names the file.
fn words_of(plan: &Plan<'_>, part: &Part, error: FetchError) -> ProductError {
    match error {
        FetchError::Cancelled(cancelled) => ProductError::Cancelled(cancelled),
        FetchError::Interrupted { attempts } | FetchError::Stalled { attempts } => {
            ProductError::from(HfError::Interrupted {
                file: plan.file.to_owned(),
                attempts,
            })
        }
        FetchError::SizeDisagreement {
            published,
            answered,
        } => ProductError::from(HfError::SizeDisagreement {
            file: name_of(part.path()),
            published,
            answered,
        }),
        FetchError::NoContentRange => ProductError::from(HfError::Malformed {
            detail: "a 206 answer carries no Content-Range".to_owned(),
        }),
        FetchError::Io(source) => ProductError::from(HfError::from(source)),
        other => ProductError::from(HfError::Malformed {
            detail: other.to_string(),
        }),
    }
}
