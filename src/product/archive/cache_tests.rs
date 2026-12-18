//! The download cache of the runtime archives (`cache`), seen through an install: a cancel at half
//! the archive leaves the part below the data root; the next install of the same file asks for the
//! rest with `Range` and `If-Range` and is served only that; a server whose file changed makes it
//! start over; a finished install leaves no entry; a digest that did not match deletes it; an entry
//! older than [`KEEP_FOR`] is gone when the next install starts; one install of a file holds the
//! part, so a second is refused; and the single-archive plan keeps the entry of a cancelled fetch.
//!
//! Loopback servers only (`fetch::range_server_tests`), every directory a `TempDir`, Unix only (the
//! staged program is a shell script). A plan served from loopback is the `Archives` plan, the one
//! the test guard of `parts` lets through: its one part is downloaded, verified, promoted and
//! unpacked exactly as a plan of several is. The single-archive plan is reached through the
//! installer's own fetch seam (`archive::Fetch`): an https URL is the only one the installer
//! takes, and the bytes a fake fetch writes are judged by the product's own digest.
//!
//! The name of a cached part is the digest a plan pins, which is all two installs of one file need
//! to agree on; a plan of other bytes has its own entry.

use super::archive_tests::{file, gzip, tar_of};
use super::cache::KEEP_FOR;
use super::strata_layout_tests::{
    self as layout, ENGINE_OK, archive_of, control_members, engine_members,
};
use super::{ArchiveError, Cache, Fetch, LoopbackHttp, Site, install_on};
use crate::product::Cancelled;
use crate::product::fetch::range_server_tests::{Behavior, RangeServer, wait_until_free};
use crate::product::fetch::{Meta, Part, Validator, meta_path, save};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, ProductPlatform, ValidationCheck,
};
use crate::testkit::{PATIENCE, TempDir, entry_names, wait_until};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// An archive with enough incompressible bytes in it that a cancel lands in the middle of it.
const PADDING: usize = 400 * 1024;

/// A chunk of a dribbled body, and the pause between two of them: the whole archive takes about a
/// second, so a cancel has room to land between two chunks.
const CHUNK: usize = 16 * 1024;
const GAP: Duration = Duration::from_millis(20);

/// Two fifths of the archive: where a transfer is stopped, so the part is a real prefix of it.
fn cut_of(bytes: &[u8]) -> usize {
    bytes.len() * 2 / 5
}

fn digest_of(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// `bytes` as another version of the same file: other bytes, so another `ETag`.
fn changed(bytes: &[u8]) -> Vec<u8> {
    let mut other = bytes.to_vec();
    other.push(0x5a);
    other
}

/// `len` bytes no compressor can shrink: the SHA-256 of a counter, concatenated, so the archive of
/// them is as long as they are and a transfer of it takes real time.
fn noise(len: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(len);
    for counter in 0u64.. {
        bytes.extend_from_slice(&Sha256::digest(counter.to_le_bytes()));
        if bytes.len() >= len {
            break;
        }
    }
    bytes.truncate(len);
    bytes
}

/// A tar.gz of a `tool` that passes its validation, and a member of `padding` noise bytes.
fn archive(padding: usize) -> Vec<u8> {
    gzip(&tar_of(vec![
        file("tool", 0o755, b"#!/bin/sh\nexit 0\n"),
        file("data.bin", 0o644, &noise(padding)),
    ]))
}

/// A plan of one archive per `(url, digest)`, all unpacked at the runtime's root: the shape the
/// loopback servers of these tests serve.
fn archives_plan(parts: &[(String, String)]) -> InstallPlan {
    InstallPlan {
        id: "demo".into(),
        backend: "llama-cpp".into(),
        label: "demo runtime".into(),
        version: "b1".into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::Archives {
            parts: parts
                .iter()
                .map(|(url, sha256)| ArchivePart {
                    url: url.clone(),
                    sha256: sha256.clone(),
                    bytes: None,
                    format: ArchiveFormat::TarGz,
                    dest: PathBuf::new(),
                    strip_components: 0,
                    include: Vec::new(),
                    exclude: Vec::new(),
                })
                .collect(),
            executable: PathBuf::from("tool"),
            required_files: Vec::new(),
            checks: vec![ValidationCheck {
                label: "the tool".into(),
                program: PathBuf::from("tool"),
                args: vec!["--version".into()],
            }],
            system_requirements: Vec::new(),
        },
        validation_args: Vec::new(),
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

/// The single-archive plan (`InstallSource::Archive`), at the https URL the installer accepts. Its
/// bytes come from a [`Fetch`], the installer's own seam.
fn archive_plan(sha256: String) -> InstallPlan {
    InstallPlan {
        id: "demo".into(),
        backend: "llama-cpp".into(),
        label: "demo runtime".into(),
        version: "b1".into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::Archive {
            url: "https://downloads.example.invalid/demo.tar.gz".into(),
            sha256,
            format: ArchiveFormat::TarGz,
            executable: PathBuf::from("tool"),
            required_files: Vec::new(),
            strip_components: 0,
        },
        validation_args: vec!["--version".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

/// A data root, a job of it, and the download cache below the root, which outlives the job.
struct Fixture {
    tmp: TempDir,
    store: JobStore,
    job: JobHandle,
    cache: Cache,
    _loopback: LoopbackHttp,
}

impl Fixture {
    fn new() -> Self {
        let tmp = TempDir::new("archive-cache");
        let store = JobStore::default();
        let job = store.create("install", tmp.join("job.log"));
        let cache = Cache::new(tmp.join("downloads"));
        Self {
            tmp,
            store,
            job,
            cache,
            _loopback: LoopbackHttp::allow(),
        }
    }

    /// The staging directory of `job`: a job of its own, a directory of its own.
    fn stage_of(&self, job: &JobHandle) -> PathBuf {
        self.tmp.join(format!("stage-{}", job.id()))
    }

    fn stage(&self) -> PathBuf {
        self.stage_of(&self.job)
    }

    /// The install of `plan` with `job`, into this fixture's stage and download cache.
    fn install_with(&self, plan: &InstallPlan, job: &JobHandle) -> Result<PathBuf, ArchiveError> {
        let stage = self.stage_of(job);
        install_on(plan, &Site::new(&stage, &self.cache), job, None, &[])
    }

    fn install(&self, plan: &InstallPlan) -> Result<PathBuf, ArchiveError> {
        self.install_with(plan, &self.job)
    }

    /// The install of `plan` whose download is `fetch`, the installer's seam for the bytes.
    fn fetch_with(
        &self,
        plan: &InstallPlan,
        job: &JobHandle,
        fetch: &Fetch,
    ) -> Result<PathBuf, ArchiveError> {
        let stage = self.stage_of(job);
        install_on(plan, &Site::new(&stage, &self.cache), job, Some(fetch), &[])
    }

    /// A second job of the same store: the install that follows a cancelled one.
    fn again(&self) -> JobHandle {
        self.store.create("install-2", self.tmp.join("job-2.log"))
    }

    /// The cache's entry for the file whose digest a plan pins.
    fn entry(&self, digest: &str) -> PathBuf {
        self.cache.part(digest)
    }

    /// Every name in the cache folder.
    fn entries(&self) -> Vec<String> {
        entry_names(self.cache.directory())
    }

    /// How many bytes the job of this fixture has taken so far.
    fn downloaded(&self) -> u64 {
        self.store.snapshots().remove(0).downloaded_bytes
    }

    /// The install of `plan` on a thread of its own, so the test can cancel it while it runs.
    fn install_on_thread(
        &self,
        plan: &InstallPlan,
    ) -> std::thread::JoinHandle<Result<PathBuf, ArchiveError>> {
        let (stage, job) = (self.stage_of(&self.job), self.job.clone());
        let downloads = self.cache.directory().to_path_buf();
        let plan = plan.clone();
        std::thread::spawn(move || {
            let _loopback = LoopbackHttp::allow();
            let cache = Cache::new(downloads);
            install_on(&plan, &Site::new(&stage, &cache), &job, None, &[])
        })
    }

    /// A server that answers every connection with the whole of `bytes`.
    fn whole(bytes: &[u8]) -> RangeServer {
        RangeServer::start(bytes, vec![Behavior::Serve { cut: None }])
    }

    /// A server that dribbles `bytes` out, one chunk per [`GAP`].
    fn dribbling(bytes: &[u8]) -> RangeServer {
        RangeServer::start(
            bytes,
            vec![Behavior::Dribble {
                chunk: CHUNK,
                gap: GAP,
            }],
        )
    }

    /// A server that sends `cut` bytes of `bytes` on the first connection and hangs up, and sends
    /// nothing at all after that: a transfer that gets `cut` bytes, is given up on, and leaves a
    /// part of exactly `cut`.
    fn stalling(bytes: &[u8], cut: usize) -> RangeServer {
        RangeServer::start(
            bytes,
            vec![
                Behavior::Serve { cut: Some(cut) },
                Behavior::Serve { cut: Some(0) },
            ],
        )
    }
}

/// The cache's entry for `digest`, as an install that stopped left it: `bytes` under the name, and
/// the record of `validator` beside them.
fn seed(cache: &Cache, digest: &str, bytes: &[u8], validator: Option<String>) -> PathBuf {
    let part = cache.part(digest);
    std::fs::write(&part, bytes).unwrap();
    let meta = Meta {
        validator: validator.map(Validator::ETag),
        total: u64::try_from(bytes.len()).ok(),
    };
    save(&part, &meta).unwrap();
    part
}

/// Puts `path` `days` in the past: the age the sweep judges, which a test names as the file's own.
fn age(path: &Path, days: u64) {
    let day = Duration::from_secs(24 * 60 * 60);
    let when = SystemTime::now()
        .checked_sub(day.saturating_mul(u32::try_from(days).unwrap_or(u32::MAX)))
        .unwrap_or(SystemTime::now());
    OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

/// The last component of `path`, as a name in the sorted list of a directory.
fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// An install of one archive, cancelled once half of its bytes have arrived, on a thread of its
/// own. Returns how many bytes the part in the cache came to; its record is beside them.
fn cancel_at_half(fixture: &Fixture, bytes: &[u8]) -> usize {
    let server = Fixture::dribbling(bytes);
    let plan = archives_plan(&[(server.url(), digest_of(bytes))]);
    let installing = fixture.install_on_thread(&plan);
    let half = bytes.len() / 2;
    wait_until("half the archive to arrive", PATIENCE, || {
        fixture.downloaded() >= half as u64
    });

    fixture.store.cancel(fixture.job.id()).unwrap();
    let error = installing.join().unwrap().unwrap_err();

    assert!(matches!(error, ArchiveError::Cancelled(_)), "{error:?}");
    std::fs::read(fixture.entry(&digest_of(bytes)))
        .unwrap()
        .len()
}

// ---- what a cancelled install leaves ----------------------------------------------------

#[test]
fn a_cancel_at_half_the_archive_leaves_the_part_in_the_cache() {
    let fixture = Fixture::new();
    let bytes = archive(PADDING);
    let digest = digest_of(&bytes);
    cancel_at_half(&fixture, &bytes);
    let part = fixture.entry(&digest);

    let kept = std::fs::read(&part).unwrap();
    assert!(
        kept.len() >= CHUNK,
        "{} bytes: the part is not in the cache",
        kept.len()
    );
    assert!(
        kept.len() < bytes.len(),
        "{} bytes: the whole archive arrived, so nothing was left to continue",
        kept.len()
    );
    let prefix = cut_of(&bytes).min(kept.len());
    assert_eq!(
        &kept[..prefix],
        &bytes[..prefix],
        "the bytes kept are the first bytes of the file, in order"
    );
    assert!(
        meta_path(&part).is_file(),
        "the record of the version is beside the part: it is what a resume asks for"
    );
    assert!(
        !fixture.stage().join("part-1.download").exists(),
        "an unverified part is never in the job's staging folder"
    );
    assert_eq!(
        fixture.entries(),
        vec![
            format!("{digest}.download"),
            format!("{digest}.download.meta")
        ],
        "the cache holds the part and its record, and nothing else"
    );
    wait_until_free(&part);
}

#[test]
fn a_single_archive_install_that_is_cancelled_keeps_its_part_and_the_next_finishes_it() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let fixture = Fixture::new();
    let bytes = archive(PADDING);
    let digest = digest_of(&bytes);
    let stopped_at = cut_of(&bytes);
    // What the seam saw where the installer sent it: 0 for the first install, the kept part for
    // the next one. That is the proof the second install continues the file, and does not start a
    // new one beside it.
    let seen = Arc::new(AtomicUsize::new(usize::MAX));
    let found = Arc::clone(&seen);
    let fetch: Fetch = Arc::new(move |_url, destination, _job| {
        let have = std::fs::metadata(destination)
            .map(|meta| usize::try_from(meta.len()).unwrap_or(0))
            .unwrap_or(0);
        found.store(have, Ordering::SeqCst);
        if have == 0 {
            std::fs::write(destination, &bytes[..stopped_at]).map_err(ArchiveError::Io)?;
            return Err(Cancelled.into());
        }
        std::fs::write(destination, &bytes).map_err(ArchiveError::Io)
    });
    let plan = archive_plan(digest.clone());

    let error = fixture.fetch_with(&plan, &fixture.job, &fetch).unwrap_err();

    assert!(matches!(error, ArchiveError::Cancelled(_)), "{error:?}");
    assert_eq!(
        seen.load(Ordering::SeqCst),
        0,
        "the first install started the file"
    );
    assert_eq!(
        std::fs::read(fixture.entry(&digest)).unwrap().len(),
        stopped_at,
        "the cancelled install left its bytes in the cache"
    );
    assert!(
        !fixture.stage().join("backend.download").exists(),
        "an unverified file is never in the job's staging folder"
    );

    let payload = fixture.fetch_with(&plan, &fixture.again(), &fetch).unwrap();

    assert_eq!(
        seen.load(Ordering::SeqCst),
        stopped_at,
        "the next install was sent to the part that is there"
    );
    assert!(
        payload.join("tool").is_file(),
        "the runtime is in the stage"
    );
    assert!(
        fixture.entries().is_empty(),
        "and a finished install leaves nothing: {:?}",
        fixture.entries()
    );
}

// ---- the next install of the same file --------------------------------------------------

#[test]
fn the_next_install_of_the_same_file_asks_for_the_rest_and_is_served_only_that() {
    let fixture = Fixture::new();
    let bytes = archive(PADDING);
    let digest = digest_of(&bytes);
    let kept = cancel_at_half(&fixture, &bytes);
    let server = Fixture::whole(&bytes);
    let plan = archives_plan(&[(server.url(), digest)]);

    let payload = fixture.install_with(&plan, &fixture.again()).unwrap();

    assert!(
        payload.join("tool").is_file(),
        "the runtime is in the stage"
    );
    assert_eq!(
        server.ranges(),
        vec![Some(format!("bytes={kept}-"))],
        "one request, for the byte the part ends at: the {kept} bytes that were in the cache were \
         not asked for again"
    );
    assert_eq!(
        server.if_ranges(),
        vec![server.validator()],
        "asked for the rest of the version the part's record names"
    );
    assert!(
        fixture.entries().is_empty(),
        "a finished install leaves nothing behind: {:?}",
        fixture.entries()
    );
}

#[test]
fn a_file_the_cache_already_holds_is_never_downloaded_again() {
    let fixture = Fixture::new();
    let bytes = archive(PADDING);
    let digest = digest_of(&bytes);
    let server = Fixture::whole(&bytes);
    fixture.cache.prepare().unwrap();
    seed(&fixture.cache, &digest, &bytes, server.validator());
    let plan = archives_plan(&[(server.url(), digest)]);

    let payload = fixture.install(&plan).unwrap();

    assert!(
        payload.join("tool").is_file(),
        "the runtime is in the stage"
    );
    assert!(
        server.requests().is_empty(),
        "the server was asked at all: {:?}",
        server.requests()
    );
    assert!(
        fixture.entries().is_empty(),
        "and the entry it read is gone: {:?}",
        fixture.entries()
    );
}

#[test]
fn a_server_whose_file_changed_starts_the_next_install_over() {
    let fixture = Fixture::new();
    let old = archive(PADDING);
    let digest = digest_of(&old);
    let cut = cut_of(&old);
    let first = Fixture::stalling(&old, cut);
    let first_version = first.validator();
    let plan = archives_plan(&[(first.url(), digest.clone())]);
    assert!(matches!(
        fixture.install(&plan).unwrap_err(),
        ArchiveError::Part { number: 1, .. }
    ));
    // The bytes behind the URL are another version now: the answer to a range of the old one is the
    // whole new file, and the part cannot be continued into it.
    let changed = changed(&old);
    drop(first);
    let server = Fixture::whole(&changed);

    let error = fixture
        .install_with(&archives_plan(&[(server.url(), digest)]), &fixture.again())
        .unwrap_err();

    assert!(
        matches!(
            error,
            ArchiveError::Part {
                number: 1,
                ref source,
                ..
            } if matches!(**source, ArchiveError::ChecksumMismatch { .. })
        ),
        "the part is the whole of the changed file, and the pinned digest refuses it: {error:?}"
    );
    assert_eq!(
        server.ranges(),
        vec![Some(format!("bytes={cut}-"))],
        "it asked for the rest of the version its record named"
    );
    assert_eq!(
        server.if_ranges(),
        vec![first_version],
        "as `If-Range`, and the server answered with the whole file it has now"
    );
    assert!(
        fixture.entries().is_empty(),
        "what came back is not the pinned file, and its bytes are deleted: {:?}",
        fixture.entries()
    );
}

// ---- what a finished install, and a wrong digest, leave ---------------------------------

#[test]
fn a_finished_install_leaves_no_entry_behind() {
    let fixture = Fixture::new();
    let bytes = archive(PADDING);
    let digest = digest_of(&bytes);
    let server = Fixture::whole(&bytes);
    let plan = archives_plan(&[(server.url(), digest.clone())]);

    let payload = fixture.install(&plan).unwrap();

    assert!(payload.join("tool").is_file());
    assert!(
        fixture.entries().is_empty(),
        "the cache is empty after a verified install: {:?}",
        fixture.entries()
    );
    assert!(
        !meta_path(&fixture.entry(&digest)).exists(),
        "the record of the file goes with the file"
    );
    assert_eq!(server.requests().len(), 1, "the file was fetched once");
}

#[test]
fn a_digest_that_did_not_match_deletes_the_entry() {
    let fixture = Fixture::new();
    let bytes = archive(PADDING);
    let server = Fixture::whole(&bytes);
    let pinned = "0".repeat(64);
    let plan = archives_plan(&[(server.url(), pinned)]);

    let error = fixture.install(&plan).unwrap_err();

    assert!(
        matches!(
            error,
            ArchiveError::Part {
                number: 1,
                ref source,
                ..
            } if matches!(**source, ArchiveError::ChecksumMismatch { .. })
        ),
        "{error:?}"
    );
    assert!(
        fixture.entries().is_empty(),
        "those bytes are wrong, and nothing continues from them: {:?}",
        fixture.entries()
    );
    assert!(
        !fixture.stage().join("part-1.download").exists(),
        "an unverified file is never staged"
    );
}

#[test]
fn the_part_of_one_file_is_held_while_an_install_runs_and_the_next_is_refused() {
    let fixture = Fixture::new();
    let bytes = archive(PADDING);
    let digest = digest_of(&bytes);
    let server = Fixture::whole(&bytes);
    fixture.cache.prepare().unwrap();
    let held = Part::lock(&fixture.entry(&digest)).unwrap().unwrap();

    let error = fixture
        .install(&archives_plan(&[(server.url(), digest)]))
        .unwrap_err();

    assert!(
        matches!(
            error,
            ArchiveError::Part {
                number: 1,
                ref source,
                ..
            } if matches!(**source, ArchiveError::CreateDownload(_))
        ),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("held by another download"),
        "{error}"
    );
    assert!(
        server.requests().is_empty(),
        "the second install asked the server for bytes it may not write"
    );
    assert!(
        !fixture.stage().join("part-1.download").exists(),
        "and wrote nothing in the stage"
    );
    drop(held);
}

// ---- the kept window --------------------------------------------------------------------

#[test]
fn an_entry_older_than_the_kept_window_is_gone_when_the_next_install_starts() {
    let fixture = Fixture::new();
    fixture.cache.prepare().unwrap();
    let bytes = archive(PADDING);
    let server = Fixture::whole(&bytes);
    let abandoned = seed(&fixture.cache, &"ee".repeat(32), b"abandoned", None);
    age(&abandoned, 8);
    age(&meta_path(&abandoned), 8);
    let fresh = seed(&fixture.cache, &"ff".repeat(32), b"younger", None);

    let payload = fixture
        .install(&archives_plan(&[(server.url(), digest_of(&bytes))]))
        .unwrap();

    assert!(payload.join("tool").is_file(), "the install ran");
    assert!(!abandoned.exists(), "an entry of eight days is gone");
    assert!(!meta_path(&abandoned).exists(), "and its record with it");
    assert_eq!(
        fixture.entries(),
        vec![name_of(&fresh), name_of(&meta_path(&fresh))],
        "an entry inside the window stays, and the install left nothing of its own"
    );
}

#[test]
fn the_sweep_takes_the_entries_past_the_window_and_the_record_left_behind() {
    let fixture = Fixture::new();
    fixture.cache.prepare().unwrap();
    let aged = seed(&fixture.cache, &"ab".repeat(32), b"bytes", None);
    // The clock the test names: one second past the window the cache keeps, so the entry written
    // now is older than the window beside it.
    let beyond = SystemTime::now()
        .checked_add(KEEP_FOR + Duration::from_secs(1))
        .unwrap_or(SystemTime::now());

    fixture.cache.sweep(beyond).unwrap();

    assert!(
        !aged.exists(),
        "an entry one second past the window is gone, with its record: {:?}",
        fixture.entries()
    );
    let young = seed(&fixture.cache, &"cd".repeat(32), b"bytes", None);
    fixture.cache.sweep(SystemTime::now()).unwrap();
    assert!(young.is_file(), "an entry inside the window stays");
    let orphan = meta_path(&fixture.entry(&"ef".repeat(32)));
    std::fs::write(&orphan, b"{}").unwrap();

    fixture.cache.sweep(SystemTime::now()).unwrap();

    assert!(
        !orphan.exists(),
        "a record beside no part vouches for nothing"
    );
    assert_eq!(
        fixture.entries(),
        vec![name_of(&young), name_of(&meta_path(&young))],
        "the sweep touches no other name"
    );
}

// ---- several archives of one plan -------------------------------------------------------

#[test]
fn a_part_of_a_multi_archive_plan_is_continued_by_the_next_install() {
    let fixture = Fixture::new();
    let control = archive_of(control_members());
    let engine = archive_of(engine_members(ENGINE_OK));
    let engine_cut = cut_of(&engine);
    let digests = [digest_of(&control), digest_of(&engine)];
    let first = (
        Fixture::whole(&control),
        Fixture::stalling(&engine, engine_cut),
    );
    let first_engine_version = first.1.validator();
    let urls = [first.0.url(), first.1.url()];

    let error = fixture
        .install(&layout::plan("0.2.9", urls, digests.clone()))
        .unwrap_err();

    assert!(
        matches!(error, ArchiveError::Part { number: 2, .. }),
        "{error:?}"
    );
    assert!(
        !fixture.cache.part(&digests[0]).exists(),
        "the archive that verified was used, and its entry is gone"
    );
    assert_eq!(
        std::fs::metadata(fixture.cache.part(&digests[1]))
            .unwrap()
            .len(),
        u64::try_from(engine_cut).unwrap_or(0),
        "the archive that did not keeps its bytes for the next install"
    );

    let again = (Fixture::whole(&control), Fixture::whole(&engine));
    let urls = [again.0.url(), again.1.url()];
    let payload = fixture
        .install_with(&layout::plan("0.2.9", urls, digests), &fixture.again())
        .unwrap();

    assert!(
        payload.join("engine/strata").is_file(),
        "both archives are in the payload"
    );
    assert_eq!(
        again.0.requests().len(),
        1,
        "the finished archive was fetched again: its entry was the install's, not a cache's"
    );
    assert_eq!(
        again.1.ranges(),
        vec![Some(format!("bytes={engine_cut}-"))],
        "the unfinished part was continued, not downloaded again"
    );
    assert_eq!(
        again.1.if_ranges(),
        vec![first_engine_version],
        "of the version its record names"
    );
    assert!(
        fixture.entries().is_empty(),
        "and a finished install leaves the cache empty: {:?}",
        fixture.entries()
    );
}
