//! The resumable download shared by the archive installer and the Hugging Face client: `Range`
//! resume, an idle timeout, an exclusive lock on the partial file, a bounded size and a
//! cancellation looked for at every chunk, with typed errors.
//!
//! A download writes into a **partial file** ([`Part`]) that it holds under an exclusive lock. The
//! rounds of a transfer ([`run`]) ask a [`Source`] for the body from where the partial ends; a
//! connection that drops or goes silent closes the round and the next one continues with
//! `Range: bytes=N-`, so a package of 0.9 GB survives a link that fails now and then. A resume asks
//! for the rest of **the version the partial holds** (`If-Range` with the server's `ETag` or
//! `Last-Modified`), and a partial an earlier call left is continued only when a record beside it
//! (`<partial>.meta`) names that version: two versions of a file are never spliced, and what is not
//! vouched for starts over. What the partial holds is still not trusted: the caller takes the
//! digest of the whole file, which is what decides.
//!
//! - [`get_file`] is the plain route, for a package at an HTTPS URL: it locks the partial, runs the
//!   rounds over an [`HttpSource`] and returns the bytes the partial holds. `product::archive`
//!   uses it.
//! - [`run`] is the engine for a source with rules of its own: `service::hf` supplies the hub's
//!   guard (the token door, every redirect hop judged) and the disk check as a [`Source`], and
//!   maps [`FetchError`] into the words of the hub client.
//!
//! # Patience, and the lack of a total deadline
//!
//! The deadline is **idle**: the longest a server may stay silent ([`Timeouts::idle`]), not the
//! longest a download may take. A transfer that keeps moving never expires; one that stops moving
//! is retried [`Policy::max_idle_rounds`] times with a doubling pause and then ends with
//! [`FetchError::Stalled`] or [`FetchError::Interrupted`], keeping the bytes that arrived. The size
//! is bounded by [`Rules::max_bytes`] (the installer's 2 GiB), announced or not.
//!
//! What becomes of the partial is the caller's: [`get_file`] removes one that holds no byte (a
//! refused request leaves nothing behind) and keeps one that holds some, because the next call
//! continues it, and it returns, unlocking the partial, before the caller takes the digest. A
//! caller that deletes the partial deletes `<partial>.meta` with it, or leaves it: a record beside
//! a partial that holds no byte is ignored. The module holds no lock but the file's: no `Mutex`,
//! so no lock order.
//!
//! The scheme is the caller's to judge, as it always was: an install plan refuses a URL that is not
//! HTTPS before a request is made, and the hub client's guard allows nothing but the hub's hosts.

mod answer;
mod error;
mod part;
mod rounds;
mod source;
mod version;

pub(super) use answer::Versioning;
#[cfg(test)]
pub(super) use answer::{Span, parse_content_range};
#[cfg(test)]
pub(super) use error::Reach;
pub(super) use error::{FetchError, Stop};
pub(super) use part::Part;
#[cfg(test)]
pub(super) use part::{open_private, still_named};
#[cfg(test)]
pub(super) use rounds::CHUNK_BYTES;
pub(super) use rounds::{Policy, Rules, run};
pub(super) use source::{HttpSource, Opening, Resume, Setback, Source, Timeouts, reach_of};
#[cfg(test)]
pub(super) use source::{Link, classify};
/// Removes the `<partial>.meta` record of a partial. A caller that deletes a partial of a file it
/// will never continue (a digest that did not match) deletes the record with it.
pub(super) use version::forget;
#[cfg(test)]
pub(super) use version::{Meta, Validator, load, meta_path, save};

use super::jobs::JobHandle;
use std::path::Path;
use std::time::Duration;

/// The deadlines, patience and size of one plain download.
#[derive(Clone, Copy, Debug)]
pub(super) struct Terms {
    pub(super) timeouts: Timeouts,
    pub(super) policy: Policy,
    /// The most bytes the file may have, announced or not.
    pub(super) max_bytes: u64,
}

impl Terms {
    /// The terms of a runtime package of at most `max_bytes`: twenty seconds to connect, a minute of
    /// silence at most, and no deadline on the whole.
    pub(super) fn installer(max_bytes: u64) -> Self {
        Self {
            timeouts: Timeouts {
                connect: Duration::from_secs(20),
                idle: Duration::from_secs(60),
            },
            // Test builds pause no time between rounds: the loopback servers of the tests have
            // nobody to be polite to, and the rounds themselves are what the tests count.
            policy: Policy::patient(if cfg!(test) {
                Duration::ZERO
            } else {
                Duration::from_secs(2)
            }),
            max_bytes,
        }
    }
}

/// Downloads `url` into `destination`, continuing the bytes already there, and returns how many
/// bytes the file holds. The partial is held under an exclusive lock until this returns.
///
/// On a failure the partial is kept when it holds a byte (the next call continues it) and removed
/// when it holds none, so a refused request leaves no file.
pub(super) fn get_file(
    url: &str,
    destination: &Path,
    terms: &Terms,
    job: &JobHandle,
) -> Result<u64, FetchError> {
    let source = HttpSource::new(url, terms.timeouts)?;
    let mut part = Part::lock(destination)
        .map_err(|source| FetchError::OpenPart {
            path: destination.to_owned(),
            source,
        })?
        .ok_or_else(|| FetchError::PartHeld {
            path: destination.to_owned(),
        })?;
    let rules = Rules {
        total: None,
        max_bytes: terms.max_bytes,
        policy: terms.policy,
        versioning: Versioning::ByValidator,
    };
    match run(&source, &mut part, &rules, job) {
        Ok(bytes) => Ok(bytes),
        Err(stop) => {
            let empty = part.len().is_ok_and(|len| len == 0);
            drop(part);
            if empty {
                // best effort: an empty partial that stays is continued or replaced by the next call
                let _ = std::fs::remove_file(destination);
                version::forget(destination);
            }
            Err(FetchError::from(stop))
        }
    }
}

#[cfg(test)]
mod fetch_tests;
#[cfg(test)]
pub(super) mod range_server_tests;
#[cfg(test)]
mod unreachable_tests;
#[cfg(test)]
mod version_tests;
