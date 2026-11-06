//! `download` on top of `product::fetch`: a runtime package that arrives in two rounds, the words
//! of every refusal of the downloader in the installer's own error type, and the part that a
//! cancelled or refused download leaves behind.
//!
//! The rounds themselves are tested in `fetch::fetch_tests`; what is pinned here is what the
//! installer makes of them.

use super::{ArchiveError, download};
use crate::product::Cancelled;
use crate::product::fetch::range_server_tests::{Behavior, RangeServer, wait_until_free};
use crate::product::fetch::{FetchError, Part};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::JobStage;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use sha2::{Digest, Sha256};
use std::io;
use std::path::PathBuf;

struct Fixture {
    tmp: TempDir,
    store: JobStore,
    job: JobHandle,
}

impl Fixture {
    fn new() -> Self {
        let tmp = TempDir::new("archive-resume");
        let store = JobStore::default();
        let job = store.create("download", tmp.join("job.log"));
        Self { tmp, store, job }
    }

    fn destination(&self) -> PathBuf {
        self.tmp.join("backend.download")
    }
}

fn package(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from(index % 241).unwrap_or(0))
        .collect()
}

#[test]
fn a_package_cut_at_forty_percent_arrives_whole_in_a_second_round() {
    let fixture = Fixture::new();
    let file = package(512 * 1024);
    let cut = file.len() * 2 / 5;
    let server = RangeServer::start(
        &file,
        vec![
            Behavior::Serve { cut: Some(cut) },
            Behavior::Serve { cut: None },
        ],
    );

    download(&server.url(), &fixture.destination(), &fixture.job).unwrap();

    let arrived = std::fs::read(fixture.destination()).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&arrived)),
        format!("{:x}", Sha256::digest(&file)),
        "the digest the install plan pins is the digest of the whole package"
    );
    assert_eq!(server.ranges(), vec![None, Some(format!("bytes={cut}-"))]);
    let snapshot = fixture.store.snapshots().remove(0);
    assert_eq!(snapshot.stage, JobStage::Downloading);
    assert_eq!(snapshot.downloaded_bytes, file.len() as u64);
}

#[test]
fn a_cancelled_download_keeps_its_bytes_and_releases_the_part() {
    let fixture = Fixture::new();
    let file = package(1024 * 1024);
    let first = 64 * 1024;
    let server = RangeServer::start(&file, vec![Behavior::Gated { first }]);
    let (url, destination, job) = (server.url(), fixture.destination(), fixture.job.clone());
    let transfer = std::thread::spawn(move || download(&url, &destination, &job));
    wait_until("the first part to arrive", PATIENCE, || {
        fixture.store.snapshots()[0].downloaded_bytes == first as u64
    });

    fixture.store.cancel(fixture.job.id()).unwrap();
    server.release();
    let error = transfer.join().unwrap().unwrap_err();

    assert!(matches!(error, ArchiveError::Cancelled(_)), "{error:?}");
    assert!(std::fs::metadata(fixture.destination()).unwrap().len() >= first as u64);
    wait_until_free(&fixture.destination());
}

#[test]
fn a_part_that_another_download_holds_is_not_written() {
    let fixture = Fixture::new();
    let server = RangeServer::start(&package(1024), vec![Behavior::Serve { cut: None }]);
    let held = Part::lock(&fixture.destination()).unwrap().unwrap();

    let error = download(&server.url(), &fixture.destination(), &fixture.job).unwrap_err();

    let words = error.to_string();
    assert!(words.contains("held by another download"), "{words}");
    assert!(server.requests().is_empty(), "nothing was asked for");
    drop(held);
}

#[test]
fn the_refusals_of_the_downloader_keep_the_installers_words() {
    let io = || io::Error::other("denied");
    let cases = [
        (
            FetchError::Cancelled(Cancelled),
            "operation cancelled".to_owned(),
        ),
        (FetchError::Io(io()), "denied".to_owned()),
        (
            FetchError::OpenPart {
                path: PathBuf::from("/stage/backend.download"),
                source: io(),
            },
            "create runtime download: denied".to_owned(),
        ),
        (
            FetchError::Status(reqwest::StatusCode::NOT_FOUND),
            "download returned HTTP 404 Not Found".to_owned(),
        ),
        (
            FetchError::TooLarge {
                announced: 3 << 30,
                limit: 2 << 30,
            },
            "runtime archive exceeds the 2 GiB safety limit".to_owned(),
        ),
        (
            FetchError::LimitExceeded { limit: 2 << 30 },
            "runtime archive exceeded the download safety limit".to_owned(),
        ),
        (
            FetchError::Interrupted { attempts: 4 },
            "read runtime download: the connection ended early 4 times in a row and the transfer \
             was given up on"
                .to_owned(),
        ),
        (
            FetchError::Stalled { attempts: 4 },
            "read runtime download: the server stopped sending data; 4 rounds in a row moved \
             nothing"
                .to_owned(),
        ),
        (
            FetchError::SizeDisagreement {
                published: 10,
                answered: 12,
            },
            "read runtime download: the file is 10 bytes and the server answered 12".to_owned(),
        ),
    ];
    for (error, text) in cases {
        assert_eq!(ArchiveError::from(error).to_string(), text);
    }
}
