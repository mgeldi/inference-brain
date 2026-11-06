//! Two versions of a file are never spliced: a file that changes between two rounds, or between two
//! calls, is downloaded again from its first byte and passes the digest of the new version; a
//! partial nobody vouches for starts over; and the record kept beside a partial survives a call.
//!
//! The server names its file with an `ETag` or a `Last-Modified` and honours `If-Range`
//! (`range_server_tests`); a file is replaced under a running download by `Behavior::CutThenReplace`.

use super::range_server_tests::{Behavior, RangeServer, Validators, wait_until_free};
use super::{
    FetchError, Meta, Policy, Terms, Timeouts, Validator, get_file, load, meta_path, save,
};
use crate::product::jobs::{JobHandle, JobStore};
use crate::testkit::TempDir;
use reqwest::header::{ETAG, HeaderMap, HeaderValue, LAST_MODIFIED};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

struct Fixture {
    tmp: TempDir,
    job: JobHandle,
    // Keeps the job registered for as long as the fixture lives.
    _store: JobStore,
}

impl Fixture {
    fn new() -> Self {
        let tmp = TempDir::new("fetch-version");
        let store = JobStore::default();
        let job = store.create("download", tmp.join("job.log"));
        Self {
            tmp,
            job,
            _store: store,
        }
    }

    fn part(&self) -> PathBuf {
        self.tmp.join("runtime.part")
    }
}

/// A file of `len` bytes; two seeds give two files that differ in every byte but share a length.
fn file(len: usize, seed: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from((index * 7 + seed * 13 + index / 251) % 251).unwrap_or(0))
        .collect()
}

fn sha256_of(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn terms(max_rounds: usize) -> Terms {
    Terms {
        timeouts: Timeouts {
            connect: Duration::from_secs(5),
            idle: Duration::from_secs(20),
        },
        policy: Policy {
            retry_pause: Duration::ZERO,
            max_idle_rounds: 3,
            max_rounds,
        },
        max_bytes: 1024 * 1024,
    }
}

fn download(server: &RangeServer, fixture: &Fixture, max_rounds: usize) -> Result<u64, FetchError> {
    get_file(
        &server.url(),
        &fixture.part(),
        &terms(max_rounds),
        &fixture.job,
    )
}

/// A call that was interrupted after `cut` bytes of `old`, as `validators` names it, and is gone.
fn leave_part(fixture: &Fixture, old: &[u8], cut: usize, validators: Validators) {
    let server = RangeServer::start_with(old, validators, vec![Behavior::Serve { cut: Some(cut) }]);
    let error = download(&server, fixture, 1).unwrap_err();
    assert!(
        matches!(error, FetchError::Interrupted { attempts: 1 }),
        "{error:?}"
    );
    // The next call locks the same part. The lock of this one goes with its handle, a moment later
    // when another test of the process is between `fork` and `exec` and holds a copy of it.
    wait_until_free(&fixture.part());
}

// ---- within one call ----------------------------------------------------------------------

#[test]
fn a_file_that_changes_between_two_rounds_restarts_and_passes_the_new_digest() {
    let fixture = Fixture::new();
    let old = file(300 * 1024, 1);
    let new = file(300 * 1024, 2);
    let cut = old.len() * 2 / 5;
    // The same length: only the version tells the two files apart.
    assert_eq!(old.len(), new.len());
    let server = RangeServer::start(
        &old,
        vec![
            Behavior::CutThenReplace {
                cut,
                with: new.clone(),
            },
            Behavior::Serve { cut: None },
        ],
    );
    let old_version = server.validator();

    download(&server, &fixture, 8).unwrap();

    let staged = std::fs::read(fixture.part()).unwrap();
    assert_eq!(
        sha256_of(&staged),
        sha256_of(&new),
        "the new version, whole"
    );
    let spliced = [&old[..cut], &new[cut..]].concat();
    assert_ne!(staged, spliced, "two versions were spliced");
    assert_eq!(
        server.ranges(),
        vec![None, Some(format!("bytes={cut}-"))],
        "the server answered the resume with the whole new file"
    );
    assert_eq!(
        server.if_ranges(),
        vec![None, old_version.clone()],
        "the resume asked for the old version only"
    );
    assert_ne!(old_version, server.validator());
}

#[test]
fn a_file_of_another_size_between_two_rounds_replaces_the_old_one_whole() {
    let fixture = Fixture::new();
    let old = file(300 * 1024, 1);
    let new = file(120 * 1024, 2);
    let server = RangeServer::start(
        &old,
        vec![
            Behavior::CutThenReplace {
                cut: 100 * 1024,
                with: new.clone(),
            },
            Behavior::Serve { cut: None },
        ],
    );

    let bytes = download(&server, &fixture, 8).unwrap();

    assert_eq!(bytes, u64::try_from(new.len()).unwrap());
    assert_eq!(
        std::fs::read(fixture.part()).unwrap(),
        new,
        "no tail of the old file"
    );
}

#[test]
fn a_server_that_ignores_if_range_is_caught_by_the_validator_of_its_206() {
    let fixture = Fixture::new();
    let old = file(300 * 1024, 1);
    let new = file(300 * 1024, 2);
    let cut = 100 * 1024;
    // After the cut the file is the new one, and the server hands out ranges of it whatever
    // `If-Range` says: its `206` carries the new version, and the client refuses to splice it.
    let server = RangeServer::start(
        &old,
        vec![
            Behavior::CutThenReplace {
                cut,
                with: new.clone(),
            },
            Behavior::IgnoresIfRange,
        ],
    );

    download(&server, &fixture, 8).unwrap();

    assert_eq!(
        server.ranges(),
        vec![None, Some(format!("bytes={cut}-")), None],
        "the 206 of the new version was dropped and the file asked for again"
    );
    assert_eq!(std::fs::read(fixture.part()).unwrap(), new);
}

#[test]
fn a_last_modified_date_is_a_validator_too() {
    let fixture = Fixture::new();
    let data = file(200 * 1024, 3);
    let cut = 50 * 1024;
    let server = RangeServer::start_with(
        &data,
        Validators::LastModified,
        vec![
            Behavior::Serve { cut: Some(cut) },
            Behavior::Serve { cut: None },
        ],
    );

    download(&server, &fixture, 8).unwrap();

    let date = server.validator().expect("the server names a date");
    assert_eq!(server.if_ranges(), vec![None, Some(date)]);
    assert_eq!(std::fs::read(fixture.part()).unwrap(), data);
}

#[test]
fn a_file_with_no_validator_is_not_resumed_but_downloaded_again() {
    // Nothing says the bytes of the second round belong to the first: the partial starts over.
    for validators in [Validators::Neither, Validators::WeakETag] {
        let fixture = Fixture::new();
        let data = file(200 * 1024, 4);
        let cut = 50 * 1024;
        let server = RangeServer::start_with(
            &data,
            validators,
            vec![
                Behavior::Serve { cut: Some(cut) },
                Behavior::Serve { cut: None },
            ],
        );

        download(&server, &fixture, 8).unwrap();

        assert_eq!(server.ranges(), vec![None, None], "{validators:?}");
        assert_eq!(
            std::fs::read(fixture.part()).unwrap(),
            data,
            "{validators:?}"
        );
    }
}

// ---- across calls -------------------------------------------------------------------------

#[test]
fn a_part_an_earlier_call_left_is_continued_when_the_server_still_has_that_version() {
    let fixture = Fixture::new();
    let data = file(300 * 1024, 5);
    let cut = data.len() * 2 / 5;
    leave_part(&fixture, &data, cut, Validators::ETag);
    let server = RangeServer::start(&data, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, 8).unwrap();

    assert_eq!(server.ranges(), vec![Some(format!("bytes={cut}-"))]);
    assert_eq!(server.if_ranges(), vec![server.validator()]);
    assert_eq!(std::fs::read(fixture.part()).unwrap(), data);
}

#[test]
fn a_part_an_earlier_call_left_is_not_spliced_with_a_changed_file() {
    let fixture = Fixture::new();
    let old = file(300 * 1024, 6);
    let new = file(300 * 1024, 7);
    let cut = old.len() * 2 / 5;
    leave_part(&fixture, &old, cut, Validators::ETag);
    let server = RangeServer::start(&new, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, 8).unwrap();

    assert_eq!(
        server.ranges(),
        vec![Some(format!("bytes={cut}-"))],
        "one request, answered with the whole new file"
    );
    assert_eq!(
        sha256_of(&std::fs::read(fixture.part()).unwrap()),
        sha256_of(&new)
    );
}

#[test]
fn a_part_longer_than_the_new_file_loses_its_tail() {
    let fixture = Fixture::new();
    let old = file(300 * 1024, 8);
    let new = file(80 * 1024, 9);
    leave_part(&fixture, &old, 200 * 1024, Validators::ETag);
    let server = RangeServer::start(&new, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, 8).unwrap();

    assert_eq!(std::fs::read(fixture.part()).unwrap(), new);
}

#[test]
fn a_part_without_a_record_starts_over() {
    let fixture = Fixture::new();
    let data = file(100 * 1024, 10);
    std::fs::write(fixture.part(), &data[..4096]).unwrap();
    let server = RangeServer::start(&data, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, 8).unwrap();

    assert_eq!(
        server.ranges(),
        vec![None],
        "nobody vouches for the 4096 bytes"
    );
    assert_eq!(std::fs::read(fixture.part()).unwrap(), data);
}

#[test]
fn a_record_that_names_no_validator_does_not_vouch_for_the_part() {
    let fixture = Fixture::new();
    let data = file(100 * 1024, 11);
    leave_part(&fixture, &data, 4096, Validators::Neither);
    assert_eq!(load(&fixture.part()).unwrap().validator, None);
    let server = RangeServer::start(&data, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, 8).unwrap();

    assert_eq!(server.ranges(), vec![None]);
    assert_eq!(std::fs::read(fixture.part()).unwrap(), data);
}

#[test]
fn a_record_beside_an_empty_part_is_ignored() {
    let fixture = Fixture::new();
    let data = file(100 * 1024, 12);
    std::fs::write(fixture.part(), b"").unwrap();
    save(
        &fixture.part(),
        &Meta {
            validator: Some(Validator::ETag("\"stale\"".to_owned())),
            total: Some(1),
        },
    )
    .unwrap();
    let server = RangeServer::start(&data, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, 8).unwrap();

    assert_eq!(server.ranges(), vec![None]);
    assert_eq!(std::fs::read(fixture.part()).unwrap(), data);
}

#[test]
fn a_complete_part_whose_record_says_so_needs_no_request() {
    let fixture = Fixture::new();
    let data = file(60 * 1024, 13);
    // One call that got the whole file, and was interrupted only in the sense that its caller never
    // came back for the result: the part is complete and the record names the version.
    std::fs::write(fixture.part(), &data).unwrap();
    save(
        &fixture.part(),
        &Meta {
            validator: Some(Validator::ETag("\"v\"".to_owned())),
            total: Some(u64::try_from(data.len()).unwrap()),
        },
    )
    .unwrap();
    let server = RangeServer::start(&data, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, 8).unwrap();

    assert!(
        server.requests().is_empty(),
        "the digest of the caller decides"
    );
    assert_eq!(std::fs::read(fixture.part()).unwrap(), data);
}

// ---- the record -----------------------------------------------------------------------------

#[test]
fn the_record_is_kept_beside_the_part_and_private() {
    let fixture = Fixture::new();
    let data = file(100 * 1024, 14);
    leave_part(&fixture, &data, 4096, Validators::ETag);

    let record = load(&fixture.part()).expect("a record beside the part");

    assert_eq!(record.total, Some(u64::try_from(data.len()).unwrap()));
    assert!(matches!(record.validator, Some(Validator::ETag(_))));
    assert!(meta_path(&fixture.part()).ends_with("runtime.part.meta"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(meta_path(&fixture.part()))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "private to the owner");
    }
}

#[test]
fn a_record_that_is_not_a_record_vouches_for_nothing() {
    let fixture = Fixture::new();
    std::fs::write(fixture.part(), b"bytes").unwrap();
    for text in [&b"not json"[..], b"{}", b"[]", &[b'x'; 5000][..]] {
        std::fs::write(meta_path(&fixture.part()), text).unwrap();
        let loaded = load(&fixture.part());
        let named = loaded.and_then(|record| record.validator);
        assert_eq!(named, None, "{:?}", String::from_utf8_lossy(text));
    }
    std::fs::remove_file(meta_path(&fixture.part())).unwrap();
    assert!(load(&fixture.part()).is_none());
}

#[test]
fn a_record_survives_a_round_trip() {
    let fixture = Fixture::new();
    for validator in [
        Some(Validator::ETag("\"abc\"".to_owned())),
        Some(Validator::LastModified(
            "Thu, 01 Jan 2026 00:00:01 GMT".to_owned(),
        )),
        None,
    ] {
        let meta = Meta {
            validator,
            total: Some(42),
        };
        save(&fixture.part(), &meta).unwrap();
        assert_eq!(load(&fixture.part()), Some(meta));
    }
}

#[test]
fn the_validator_of_an_answer_is_its_strong_etag_else_its_last_modified() {
    let headers = |pairs: &[(reqwest::header::HeaderName, &str)]| {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(name.clone(), HeaderValue::from_str(value).unwrap());
        }
        map
    };
    let date = "Thu, 01 Jan 2026 00:00:01 GMT";
    assert_eq!(
        Validator::of(&headers(&[(ETAG, "\"a\""), (LAST_MODIFIED, date)])),
        Some(Validator::ETag("\"a\"".to_owned())),
        "the tag wins"
    );
    assert_eq!(
        Validator::of(&headers(&[(ETAG, "W/\"a\""), (LAST_MODIFIED, date)])),
        Some(Validator::LastModified(date.to_owned())),
        "a weak tag vouches for nothing a range can use"
    );
    assert_eq!(Validator::of(&headers(&[(ETAG, "W/\"a\"")])), None);
    assert_eq!(Validator::of(&headers(&[(ETAG, "  ")])), None);
    assert_eq!(Validator::of(&headers(&[])), None);
    assert_eq!(
        Validator::ETag("\"a\"".to_owned()).if_range(),
        "\"a\"",
        "what a resume sends back"
    );
}
