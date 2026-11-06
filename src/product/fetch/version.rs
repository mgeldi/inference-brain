//! Which version of a file a partial belongs to, and the record that keeps the answer beside it.
//!
//! Bytes of two versions of a file must never end up in one partial: the digest would refuse the
//! result, but only after the whole download, and a restart is cheaper than a failed install. The
//! server's own name for a version is a **validator**: a strong `ETag`, else `Last-Modified`.
//! A resume sends it back as `If-Range`, and a server whose file changed answers `200` with the
//! whole new file instead of the `206` of a range of the old one; a `206` that names another
//! validator is refused the same way (`answer`).
//!
//! The validator and the size of the file are kept in `<partial>.meta` (a small private JSON
//! record, written atomically) so that a partial an earlier call left can be continued by a later
//! one. A partial without a record, or with one that names no validator, vouches for nothing and
//! starts over. Start at [`Validator::of`] and [`load`].

use crate::platform::fs::{Mode, write_atomic};
use reqwest::header::{ETAG, HeaderMap, HeaderName, LAST_MODIFIED};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// The most bytes of a record this module reads: it is two short header values and a number.
const MAX_RECORD_BYTES: u64 = 4096;

/// What the server calls one version of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::product) enum Validator {
    /// A strong entity tag, quotes included.
    ETag(String),
    /// A `Last-Modified` date, as the server wrote it.
    LastModified(String),
}

impl Validator {
    /// The validator an answer carries: its strong `ETag`, else its `Last-Modified`. A weak tag
    /// (`W/"..."`) says two files are equivalent, not that they are the same bytes, so it is not
    /// one.
    pub(in crate::product) fn of(headers: &HeaderMap) -> Option<Self> {
        header_text(headers, ETAG)
            .filter(|tag| !tag.starts_with("W/"))
            .map(|tag| Self::ETag(tag.to_owned()))
            .or_else(|| {
                header_text(headers, LAST_MODIFIED).map(|date| Self::LastModified(date.to_owned()))
            })
    }

    /// The value of the `If-Range` header that asks for a range of this version only.
    pub(in crate::product) fn if_range(&self) -> &str {
        match self {
            Self::ETag(text) | Self::LastModified(text) => text,
        }
    }
}

/// The text of a header, trimmed, when it is there and not empty.
fn header_text(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// What is kept beside a partial.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::product) struct Meta {
    pub(in crate::product) validator: Option<Validator>,
    pub(in crate::product) total: Option<u64>,
}

/// The record on disk.
#[derive(Serialize, Deserialize)]
struct Record {
    etag: Option<String>,
    last_modified: Option<String>,
    total: Option<u64>,
}

/// Where the record of the partial at `part` is.
pub(in crate::product) fn meta_path(part: &Path) -> PathBuf {
    let mut name = part.as_os_str().to_owned();
    name.push(".meta");
    PathBuf::from(name)
}

/// The record of the partial at `part`. A record that is missing, too large or not a record
/// vouches for nothing, and reads as `None`: the partial starts over.
pub(in crate::product) fn load(part: &Path) -> Option<Meta> {
    let path = meta_path(part);
    let size = std::fs::metadata(&path).ok()?.len();
    if size > MAX_RECORD_BYTES {
        return None;
    }
    let record: Record = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    let validator = match (record.etag, record.last_modified) {
        (Some(tag), _) => Some(Validator::ETag(tag)),
        (None, Some(date)) => Some(Validator::LastModified(date)),
        (None, None) => None,
    };
    Some(Meta {
        validator,
        total: record.total,
    })
}

/// Keeps `meta` beside the partial at `part`, atomically and private to the owner.
pub(in crate::product) fn save(part: &Path, meta: &Meta) -> io::Result<()> {
    let record = Record {
        etag: match &meta.validator {
            Some(Validator::ETag(tag)) => Some(tag.clone()),
            _ => None,
        },
        last_modified: match &meta.validator {
            Some(Validator::LastModified(date)) => Some(date.clone()),
            _ => None,
        },
        total: meta.total,
    };
    let bytes = serde_json::to_vec(&record).map_err(io::Error::other)?;
    write_atomic(&meta_path(part), &bytes, Mode::Private)
}

/// Removes the record of the partial at `part`.
pub(in crate::product) fn forget(part: &Path) {
    // best effort: a record that stays is overwritten, or dropped as stale beside a partial of no bytes
    let _ = std::fs::remove_file(meta_path(part));
}
