//! What the transfer knows of the file, and how it judges an answer to a round against it.
//!
//! [`Known`] is the size and the version of the file: the size the caller states, else the one the
//! first answer states (`Content-Length` of a `200`, the total of a `Content-Range`), and under
//! [`Versioning::ByValidator`] the validator the server gave the first answer (`version`). An
//! answer is judged against both ([`judge`]):
//!
//! - A `206` continues the partial when its range starts where the partial ends and it names the
//!   same version. One that names another version is a range of another file: the partial is
//!   emptied and the round asked again.
//! - A plain `200` starts the file over. A caller that stated the size refuses a different one (the
//!   file is not the one it listed); a caller that learns it takes the new size and the new version
//!   (the server answered an `If-Range` with the file as it is now).
//! - Whatever is announced or arrives above the limit ends the transfer.
//!
//! Under [`Versioning::ByValidator`] the record beside the partial (`version::save`) is kept in step
//! with what is known, and read back by the next call (`Known::restore`). Start at [`judge`].

use super::error::FetchError;
use super::part::Part;
use super::rounds::Rules;
use super::version::{self, Meta, Validator};
use reqwest::blocking::Response;
use reqwest::header::{CONTENT_RANGE, HeaderMap};
use std::io;

/// How the partial is known to belong to the file the server serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::product) enum Versioning {
    /// The caller names the version in the partial's own name (a hub partial's file name holds the
    /// SHA-256 of the file it continues), so any partial of that name continues.
    ByName,
    /// A partial continues only what the server's validator vouches for: it is asked for with
    /// `If-Range`, a partial without a record of its validator starts over, and a record is kept
    /// beside the partial for the next call.
    ByValidator,
}

/// What is known of the file while the rounds run.
pub(super) struct Known {
    total: Option<u64>,
    /// The caller stated the size: another size is a disagreement and not a new version.
    stated: bool,
    max_bytes: u64,
    versioning: Versioning,
    validator: Option<Validator>,
    /// What the record beside the partial says now.
    saved: Meta,
    /// A new version of the file took the place of the one being downloaded.
    renewed: bool,
}

/// What a judged answer asks of the round.
pub(super) enum Verdict {
    /// Copy the body, starting at this byte of the partial.
    Copy(u64),
    /// The answer was for another version of the file; the partial was emptied: ask again.
    Again,
}

impl Known {
    pub(super) fn new(rules: &Rules) -> Result<Self, FetchError> {
        let mut known = Self {
            total: None,
            stated: rules.total.is_some(),
            max_bytes: rules.max_bytes,
            versioning: rules.versioning,
            validator: None,
            saved: Meta::default(),
            renewed: false,
        };
        if let Some(total) = rules.total {
            known.learn(total)?;
        }
        Ok(known)
    }

    pub(super) fn total(&self) -> Option<u64> {
        self.total
    }

    /// Whether the partial can be continued: its version is named, or the server vouched for it.
    pub(super) fn vouched(&self) -> bool {
        self.versioning == Versioning::ByName || self.validator.is_some()
    }

    /// The validator a resumed round asks the server to match, `None` when the version is named.
    pub(super) fn validator(&self) -> Option<&Validator> {
        self.validator.as_ref()
    }

    /// The largest size a partial can have and still be a prefix of the file.
    pub(super) fn ceiling(&self) -> u64 {
        self.total.unwrap_or(self.max_bytes)
    }

    /// Whether a new version took the place of the old one since the last time this was asked.
    pub(super) fn take_renewed(&mut self) -> bool {
        std::mem::take(&mut self.renewed)
    }

    /// Takes `total` as the size of the file, unless it is above the limit.
    fn learn(&mut self, total: u64) -> Result<(), FetchError> {
        if total > self.max_bytes {
            return Err(FetchError::TooLarge {
                announced: total,
                limit: self.max_bytes,
            });
        }
        self.total = Some(total);
        Ok(())
    }

    /// The length of the partial after `read` more bytes, checked against the size and the limit.
    pub(super) fn grow(&self, written: u64, read: usize) -> Result<u64, FetchError> {
        let next = written.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        if let Some(total) = self.total.filter(|total| next > *total) {
            return Err(FetchError::SizeDisagreement {
                published: total,
                answered: next,
            });
        }
        if next > self.max_bytes {
            return Err(FetchError::LimitExceeded {
                limit: self.max_bytes,
            });
        }
        Ok(next)
    }

    /// Reads the record an earlier call left beside the partial. A partial that holds no byte, or
    /// whose record names no validator, vouches for nothing and starts over.
    pub(super) fn restore(&mut self, part: &mut Part) -> io::Result<()> {
        if self.versioning != Versioning::ByValidator {
            return Ok(());
        }
        let held = part.len()? > 0;
        let record = version::load(part.path())
            .filter(|meta| held && meta.validator.is_some())
            .filter(|meta| meta.total.is_none_or(|total| total <= self.max_bytes));
        let Some(meta) = record else {
            if held {
                part.restart()?;
            }
            version::forget(part.path());
            return Ok(());
        };
        self.validator = meta.validator.clone();
        if !self.stated {
            self.total = meta.total;
        }
        self.saved = meta;
        Ok(())
    }

    /// Keeps the record beside the partial in step with what is known.
    pub(super) fn persist(&mut self, part: &Part) -> io::Result<()> {
        if self.versioning != Versioning::ByValidator {
            return Ok(());
        }
        let now = Meta {
            validator: self.validator.clone(),
            total: self.total,
        };
        if now != self.saved {
            version::save(part.path(), &now)?;
            self.saved = now;
        }
        Ok(())
    }

    /// Whether the answer's headers name a version other than the one being downloaded.
    fn names_another_version(&self, headers: &HeaderMap) -> bool {
        let mine = self.validator.as_ref();
        let theirs = Validator::of(headers);
        mine.zip(theirs.as_ref())
            .is_some_and(|(mine, theirs)| mine != theirs)
    }

    /// The version being downloaded is gone: what was known of it goes with it.
    fn renew(&mut self) {
        self.validator = None;
        if !self.stated {
            self.total = None;
        }
        self.renewed = true;
    }
}

/// The answer of a round, judged against what is known: where the copy starts, or a request to ask
/// again.
pub(super) fn judge(
    answer: &Response,
    from: u64,
    known: &mut Known,
    part: &mut Part,
) -> Result<Verdict, FetchError> {
    if answer.status().as_u16() == 206 {
        return continues(answer, from, known, part);
    }
    starts_over(answer, from, known, part).map(Verdict::Copy)
}

/// A `206`: it must carry the bytes from where the partial ends, of the file the transfer knows.
fn continues(
    answer: &Response,
    from: u64,
    known: &mut Known,
    part: &mut Part,
) -> Result<Verdict, FetchError> {
    if known.names_another_version(answer.headers()) {
        // A range of another file than the one in the partial: never spliced.
        part.restart()?;
        known.renew();
        return Ok(Verdict::Again);
    }
    let span = content_range(answer).ok_or(FetchError::NoContentRange)?;
    if span.start != from || known.total.is_some_and(|total| total != span.total) {
        return Err(FetchError::SizeDisagreement {
            published: known.total.unwrap_or(span.total),
            answered: span.total,
        });
    }
    known.learn(span.total)?;
    Ok(Verdict::Copy(from))
}

/// A plain answer: the whole file from its first byte. A partial is not continued by it.
fn starts_over(
    answer: &Response,
    from: u64,
    known: &mut Known,
    part: &mut Part,
) -> Result<u64, FetchError> {
    let announced = answer.content_length();
    if known.stated {
        let total = known.total.unwrap_or_default();
        if announced.unwrap_or(total) != total {
            return Err(FetchError::SizeDisagreement {
                published: total,
                answered: announced.unwrap_or(total),
            });
        }
    } else {
        known.total = None;
        if let Some(size) = announced {
            known.learn(size)?;
        }
    }
    if known.versioning == Versioning::ByValidator {
        let now = Validator::of(answer.headers());
        known.renewed |= known.validator.is_some() && known.validator != now;
        known.validator = now;
    }
    if from > 0 {
        // The server will not continue this file, or it is another file: the file starts over.
        part.restart()?;
    }
    Ok(0)
}

/// The span one `206` answer covers.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::product) struct Span {
    pub(in crate::product) start: u64,
    pub(in crate::product) total: u64,
}

/// The bytes of a `Content-Range: bytes <start>-<end>/<total>`.
fn content_range(answer: &Response) -> Option<Span> {
    let text = answer.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    parse_content_range(text)
}

/// The span a `Content-Range` header value states.
pub(in crate::product) fn parse_content_range(text: &str) -> Option<Span> {
    let (_, rest) = text.split_once("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, _) = range.split_once('-')?;
    Some(Span {
        start: start.parse().ok()?,
        total: total.trim().parse().ok()?,
    })
}
