//! The transfer: the bytes a synthetic hub serves, the digest that decides, the cancellation, the
//! resume of a dropped connection, and the token that must never surface. Every hub here is the
//! loopback one of `fake_hub_tests`, every repository and file name invented, and every body a
//! sequence the test computed the SHA-256 of.

use super::TOKEN_CREDENTIAL;
use super::fake_hub_tests::{
    COMMIT, FakeHub, Fixture, REPO, Serving, alt_weights, repo_info, staged_parts, weights,
};
use crate::product::types::{JobStage, JobStatus};
use crate::product::{ProductAction, ProductError, ProductPaths};
use crate::testkit::{PATIENCE, wait_until};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The file of the fixtures.
const FILE: &str = "Widget-7B-Q4_K_M.gguf";
/// The canary of the token tests: shaped as a test token, never as a real one.
const CANARY: &str = "ib_test_6d98e192e0c830d32a001c71ac58d103";

fn download(
    fixture: &Fixture,
    repo: &str,
    file: &str,
    expected_sha256: &str,
) -> Result<(Value, String), crate::product::ProductError> {
    fixture.run(ProductAction::DownloadModel {
        repo: repo.to_owned(),
        file: file.to_owned(),
        expected_sha256: expected_sha256.to_owned(),
        add: None,
        parts: Vec::new(),
    })
}

/// The name a download of the fixture's file takes in the models folder.
fn target_of(paths: &ProductPaths) -> PathBuf {
    paths
        .models
        .join("acme-lab")
        .join("widget-7b-gguf")
        .join(FILE)
}

#[test]
fn a_verified_file_lands_in_the_models_folder_and_nothing_is_registered() {
    let (body, digest) = weights(300 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body.clone()),
    );
    let fixture = Fixture::at(&hub);

    let (answer, message) = download(&fixture, REPO, FILE, &digest)
        .expect("the hub serves the file and the digest is the hub's own");

    // The bytes, at the name the client writes, with the mode of a private file.
    let target = target_of(&fixture.service.inner.paths);
    assert_eq!(std::fs::read(&target).expect("the file is there"), body);
    assert!(
        staged_parts(&fixture.service.inner.paths).is_empty(),
        "the staged partial outlived the download"
    );
    let models = std::fs::read_dir(&fixture.service.inner.paths.models)
        .expect("the models folder is there")
        .count();
    assert_eq!(models, 1, "one file, in the repository's own folder");
    // The job's result: what a window shows, and the words it ends with.
    assert_eq!(answer["repo"], REPO);
    assert_eq!(answer["file"], FILE);
    assert_eq!(answer["bytes"], body.len() as u64);
    assert_eq!(answer["sha256"], digest);
    assert_eq!(answer["licence"], "mit");
    assert_eq!(answer["path"], &*target.to_string_lossy());
    for words in [
        "written to the models folder",
        "verified against the SHA-256",
        "no model was registered",
        FILE,
        REPO,
    ] {
        assert!(message.contains(words), "{words} missing: {message}");
    }
    // The synchronous action reports its last stage; `dispatch` is what ends a job (rule 16 of the
    // service: the worker, not the action, calls `succeed`).
    assert_eq!(fixture.snapshot().stage, JobStage::Publishing);
    // The catalog was not touched: no model row was written by a download.
    let catalog = std::fs::read_to_string(&fixture.service.inner.paths.catalog).expect("a catalog");
    assert!(
        !catalog.contains(REPO) && !catalog.contains(FILE),
        "the download registered something: {catalog}"
    );
    // Every call the hub saw, in order, and no token in any of them.
    let calls = hub
        .requests()
        .iter()
        .map(|seen| seen.path.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        calls,
        vec![
            format!("/api/models/{REPO}"),
            format!("/acme-lab/widget-7b-gguf/resolve/{COMMIT}/{FILE}"),
        ],
        "{calls:?}"
    );
    assert!(
        hub.requests()[1].header("authorization").is_none(),
        "an unauthenticated download sent a token it did not have"
    );
}

#[test]
fn a_download_whose_hash_differs_is_deleted_and_reported() {
    // The bytes the hub serves are complete and of the published size, and are not the bytes its
    // published digest stands for.
    let (want, digest) = weights(300 * 1024);
    let (served, _) = alt_weights(300 * 1024);
    assert_eq!(served.len(), want.len(), "the same size, other bytes");
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, want.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(served),
    );
    let fixture = Fixture::at(&hub);
    let before = fixture.tree();

    let error = download(&fixture, REPO, FILE, &digest)
        .expect_err("bytes that are not the digest's are not a file");

    let words = error.to_string();
    assert!(words.contains("SHA-256"), "{words}");
    assert!(words.contains("deleted"), "{words}");
    assert!(
        words.contains("nothing was written to the models folder"),
        "{words}"
    );
    assert!(
        words.contains(&digest),
        "the refusal states the digest: {words}"
    );
    assert!(words.contains(FILE), "{words}");
    // Nothing is left: no file in the models folder, no partial in staging.
    assert!(
        !target_of(&fixture.service.inner.paths).exists(),
        "a file whose digest is not the hub's was published"
    );
    assert!(
        staged_parts(&fixture.service.inner.paths).is_empty(),
        "a partial outlived the refusal"
    );
    let mut after = fixture.tree();
    // The job log and the catalog of an opened service are the same set of names; nothing was added.
    after.retain(|name| !name.starts_with("logs/"));
    let mut before = before;
    before.retain(|name| !name.starts_with("logs/"));
    assert_eq!(after, before, "the failed download left a file behind");
    // The job the action reported on is the refusal's own: the same words, and no `complete` stage.
    let snapshot = fixture.snapshot();
    assert_ne!(snapshot.stage, JobStage::Publishing, "{snapshot:?}");
    assert!(
        snapshot.downloaded_bytes > 0,
        "the job never reported the bytes it took: {snapshot:?}"
    );
}

#[test]
fn cancel_leaves_no_partial_file_in_the_models_folder() {
    let (body, digest) = weights(300 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Paced {
            first: 128 * 1024,
            body,
        },
    );
    let fixture = Fixture::at(&hub);
    let job = fixture.job.clone();
    let service = fixture.service.clone();
    let (repo, file) = (REPO.to_owned(), FILE.to_owned());
    let running = std::thread::spawn(move || {
        service.run_action(
            ProductAction::DownloadModel {
                repo,
                file,
                expected_sha256: digest,
                add: None,
                parts: Vec::new(),
            },
            &job,
        )
    });

    // The first part has arrived and is staged; the rest is the hub's to send, and it waits.
    wait_until("the first bytes to be staged", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == 128 * 1024
    });
    assert_eq!(fixture.snapshot().stage, JobStage::Downloading);
    fixture
        .service
        .cancel_job(fixture.job.id())
        .expect("the job is running");
    hub.release();

    let error = running
        .join()
        .expect("the job ended")
        .expect_err("a cancelled download is not a success");
    assert_eq!(error.to_string(), "operation cancelled", "{error}");
    // The models folder holds no partial file, and staging keeps no leftover of the job.
    assert!(
        !target_of(&fixture.service.inner.paths).exists(),
        "a cancelled download published a file"
    );
    assert!(
        staged_parts(&fixture.service.inner.paths).is_empty(),
        "a cancelled download left a partial in staging"
    );
    let models = &fixture.service.inner.paths.models;
    let left = names_in(models);
    assert!(left.is_empty(), "the models folder holds {left:?}");
    // The job's own last words: it stopped in the download step, and the cancel is what ended it.
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.stage, JobStage::Downloading, "{snapshot:?}");
    assert!(
        snapshot.downloaded_bytes <= 300 * 1024,
        "more than the body was reported: {snapshot:?}"
    );
}

/// The names directly under `directory`, for an assertion that a folder is empty.
fn names_in(directory: &Path) -> Vec<String> {
    std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn resume_continues_after_a_dropped_connection() {
    let (body, digest) = weights(300 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::DropsAfter {
            first: 128 * 1024,
            body: body.clone(),
        },
    );
    let fixture = Fixture::at(&hub);

    download(&fixture, REPO, FILE, &digest).expect("the second round finishes the file");

    // Two resolve calls: the first was cut, the second asked for the rest where the partial ended.
    let calls = hub.requests();
    let resolves = calls
        .iter()
        .filter(|seen| seen.path.contains("/resolve/"))
        .collect::<Vec<_>>();
    assert_eq!(resolves.len(), 2, "one resume, not {resolves:?}");
    assert_eq!(resolves[0].header("range"), None);
    assert_eq!(
        resolves[1].header("range"),
        Some("bytes=131072-"),
        "the resume does not ask where the partial ended"
    );
    // The file is the whole body: the resumed bytes follow the staged ones, and the digest decides.
    let target = target_of(&fixture.service.inner.paths);
    assert_eq!(std::fs::read(&target).expect("the file is there"), body);
    assert!(staged_parts(&fixture.service.inner.paths).is_empty());
    assert_eq!(
        fixture.snapshot().stage,
        JobStage::Publishing,
        "the second round published the file"
    );
}

#[test]
fn the_transfer_stops_when_the_size_is_not_the_published_one() {
    // The hub's listing states 4096 bytes and serves 2048: the file is not written, in words that
    // name both sizes.
    let (body, digest) = weights(2048);
    let hub = FakeHub::start(
        vec![(REPO, repo_info(&digest, 4096, Some("mit"), false))],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);

    let error = download(&fixture, REPO, FILE, &digest).expect_err("a short body is not the file");
    let words = error.to_string();
    assert!(words.contains("published 4096 bytes"), "{words}");
    assert!(words.contains("served 2048"), "{words}");
    assert!(!target_of(&fixture.service.inner.paths).exists());
    assert!(staged_parts(&fixture.service.inner.paths).is_empty());
}

#[test]
fn the_progress_of_a_download_moves_forward_on_the_job() {
    let (body, digest) = weights(300 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Paced {
            first: 128 * 1024,
            body,
        },
    );
    let fixture = Fixture::at(&hub);
    let job = fixture.job.clone();
    let service = fixture.service.clone();
    let (repo, file) = (REPO.to_owned(), FILE.to_owned());
    let running = std::thread::spawn(move || {
        service.run_action(
            ProductAction::DownloadModel {
                repo,
                file,
                expected_sha256: digest,
                add: None,
                parts: Vec::new(),
            },
            &job,
        )
    });

    wait_until("the first chunk to be reported", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == 128 * 1024
    });
    let midway = fixture.snapshot();
    assert_eq!(midway.total_bytes, Some(300 * 1024));
    assert_eq!(midway.status, JobStatus::Running);
    assert_eq!(midway.stage, JobStage::Downloading);
    assert_eq!(midway.message, "Downloaded 128.0 KiB");
    let fraction = midway.progress.expect("a known size gives a fraction");
    assert!(fraction > 0.4 && fraction < 0.5, "{fraction}");

    hub.release();
    running
        .join()
        .expect("the job ended")
        .expect("the download finishes");
    let done = fixture.snapshot();
    assert_eq!(done.downloaded_bytes, 300 * 1024);
    assert_eq!(done.progress, Some(1.0));
    assert_eq!(
        done.stage,
        JobStage::Publishing,
        "the job ends in the publish step"
    );
}

#[test]
fn the_token_is_never_logged_or_put_in_an_error() {
    // A hub that echoes the request's Authorization header into its refusal: the only way a token
    // can come back into a message is through the words of a refusal, and those words pass through
    // the door's own redaction.
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Refused {
            status: 403,
            words: "the token {auth} was refused by the hub".to_owned(),
        },
    );
    let fixture = Fixture::with_token(&hub, CANARY);

    let error = download(&fixture, REPO, FILE, &digest).expect_err("the hub refused the transfer");

    // The hub's record of what the client sent.
    let calls = hub.requests();
    let sent = calls
        .iter()
        .filter_map(|seen| seen.header("authorization"))
        .collect::<Vec<_>>();
    // The hub is one origin here, and the token went to it on every call the client made. That a
    // hop to another origin never sees it is `transfer_tests`'s business.
    assert_eq!(
        sent.len(),
        calls.len(),
        "the guarded calls: {sent:?} / {calls:?}"
    );
    assert!(
        sent.iter()
            .all(|header| *header == format!("Bearer {CANARY}")),
        "{sent:?}"
    );
    // And it is in nothing the product shows, logs, serialises or keeps.
    let words = error.to_string();
    assert!(words.contains("403"), "{words}");
    assert!(
        words.contains("[token]"),
        "the words are not the redacted ones: {words}"
    );
    for text in [
        words,
        format!("{error:?}"),
        crate::testkit::error_chain(&error),
        fixture.snapshot().message,
        fixture.snapshot().error.unwrap_or_default(),
        format!("{:?}", fixture.snapshot()),
        format!("{:?}", fixture.service.snapshot()),
        serde_json::to_string(&fixture.service.snapshot()).unwrap_or_default(),
    ] {
        assert!(!text.contains(CANARY), "the token is in a message: {text}");
        assert!(
            !text.contains("Bearer ib_test"),
            "a bearer header is in: {text}"
        );
    }
    // Nothing was written.
    assert!(!target_of(&fixture.service.inner.paths).exists());
    assert!(staged_parts(&fixture.service.inner.paths).is_empty());
}

#[test]
fn a_gated_repo_that_the_hub_refuses_says_so_in_the_transfer() {
    // The listing says nothing (a public card) and the bytes answer 401 with the hub's `GatedRepo`:
    // the refusal is the door's words, naming the credential to store.
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Refused {
            status: 401,
            words: "Access to this model is restricted. Please log in.".to_owned(),
        },
    );
    let fixture = Fixture::at(&hub);

    let error = download(&fixture, REPO, FILE, &digest).expect_err("a gated transfer is refused");
    let words = error.to_string();
    assert!(words.contains("is gated"), "{words}");
    assert!(words.contains(TOKEN_CREDENTIAL), "{words}");
    assert!(
        words.contains(REPO),
        "the refusal names the repository: {words}"
    );
    assert!(!target_of(&fixture.service.inner.paths).exists());
}

#[test]
fn a_signed_redirect_to_the_hub_cdn_is_followed() {
    // The hub's own shape: a 302 to a signed URL. The hop is judged, followed, and its query is
    // never part of a message.
    let (body, digest) = weights(64 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::ViaCdn(body.clone()),
    );
    let fixture = Fixture::at(&hub);

    download(&fixture, REPO, FILE, &digest).expect("the client follows the hub's own redirect");

    let calls = hub
        .requests()
        .iter()
        .map(|seen| seen.path.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        calls,
        vec![
            format!("/api/models/{REPO}"),
            format!("/acme-lab/widget-7b-gguf/resolve/{COMMIT}/{FILE}"),
            super::fake_hub_tests::CDN_PATH.to_owned(),
        ],
        "{calls:?}"
    );
    assert_eq!(
        std::fs::read(target_of(&fixture.service.inner.paths)).expect("the file is there"),
        body
    );
}

#[test]
fn a_redirect_to_a_foreign_host_is_refused_and_no_request_goes_there() {
    let (body, digest) = weights(4096);
    for location in [
        "https://evil.invalid/cdn/bytes",
        "https://huggingface.co.attacker.invalid/cdn",
        "http://metadata.invalid/latest/meta-data/",
        "https://cdn.invalid:8443/signed?Signature=MEUCIQ",
    ] {
        let hub = FakeHub::start(
            vec![(
                REPO,
                repo_info(&digest, body.len() as u64, Some("mit"), false),
            )],
            serde_json::json!([]),
            Serving::Redirect {
                location: location.to_owned(),
            },
        );
        let fixture = Fixture::at(&hub);

        let error = download(&fixture, REPO, FILE, &digest)
            .expect_err("a hop off the hub's hosts is not a download");
        let words = error.to_string();
        assert!(words.contains("not a Hugging Face host"), "{words}");
        assert!(words.contains("transfer stopped"), "{words}");
        assert!(
            !words.contains("MEUCIQ") && !words.contains("Signature"),
            "the signed target is named: {words}"
        );
        // The hub saw the listing and the first resolve, and nothing else: no request followed the
        // hop, and no token travelled with one.
        let paths = hub
            .requests()
            .iter()
            .map(|seen| seen.address())
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), 2, "the hop was asked: {paths:?}");
        assert!(
            paths[1].contains(&format!("/resolve/{COMMIT}/")),
            "the second call is the resolve: {paths:?}"
        );
    }
}

#[test]
fn an_existing_target_is_not_overwritten() {
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    let target = target_of(&fixture.service.inner.paths);
    crate::platform::fs::private_directory(target.parent().expect("the folder of a file")).unwrap();
    std::fs::write(&target, b"someone else's file, kept").unwrap();

    let error = download(&fixture, REPO, FILE, &digest)
        .expect_err("a name that is taken is not the caller's to replace");

    assert!(matches!(
        error,
        ProductError::HuggingFace(super::HfError::ExistingFileDiffers { .. })
    ));
    let words = error.to_string();
    assert!(words.contains("already exists"), "{words}");
    assert!(words.contains("nothing was overwritten"), "{words}");
    assert_eq!(
        std::fs::read(&target).expect("the file is there"),
        b"someone else's file, kept",
        "an existing model file was replaced"
    );
    // The name is not the caller's, and finding that out is not worth a transfer: the hub is not
    // asked and no byte is staged.
    assert!(
        hub.requests().is_empty(),
        "a name that is taken was fetched again: {:?}",
        hub.requests()
    );
    assert!(
        staged_parts(&fixture.service.inner.paths).is_empty(),
        "a copy was staged for a name that is taken"
    );
}

#[test]
fn an_existing_target_is_refused_before_the_hub_is_asked() {
    // The target is there **and is the file this download would write**: the bytes the hub serves
    // are the bytes on disk. Fetching them again — up to 200 GiB — to be told the name is taken is
    // the defect, together with the verified copy that stayed in staging for good.
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body.clone()),
    );
    let fixture = Fixture::at(&hub);
    let target = target_of(&fixture.service.inner.paths);
    crate::platform::fs::private_directory(target.parent().expect("the folder of a file")).unwrap();
    std::fs::write(&target, &body).expect("the same bytes are already there");

    let error = download(&fixture, REPO, FILE, &digest)
        .expect_err("the file is in the models folder already");

    let words = error.to_string();
    assert!(words.contains("already exists"), "{words}");
    assert!(words.contains("nothing was downloaded"), "{words}");
    assert!(
        hub.requests().is_empty(),
        "the hub was asked before the name was looked at: {:?}",
        hub.requests()
    );
    assert_eq!(
        std::fs::read(&target).expect("the file is there"),
        body,
        "the existing file was touched"
    );
    assert!(
        staged_parts(&fixture.service.inner.paths).is_empty(),
        "the verified bytes were staged a second time"
    );
    assert!(
        names_in(&fixture.service.inner.paths.staging).is_empty(),
        "the refusal left folders of a download that never started: {:?}",
        fixture.tree()
    );
}

#[test]
fn a_name_that_climbs_out_of_a_folder_is_refused_before_anything_is_asked() {
    let (body, digest) = weights(4096);
    for (repo, file) in [
        ("acme-lab/../../evil", FILE),
        ("acme-lab/..", FILE),
        ("acme-lab/two/parts", FILE),
        ("../widget-7b-gguf", FILE),
        ("acme lab/widget-7b-gguf", FILE),
        (REPO, "../Widget-7B-Q4_K_M.gguf"),
        (REPO, "C:Widget-7B-Q4_K_M.gguf"),
        (REPO, "notes.md"),
        (REPO, ".."),
        (REPO, "Widget-7B-Q4_K_M.gguf/../evil.gguf"),
    ] {
        let hub = FakeHub::start(
            vec![(
                REPO,
                repo_info(&digest, body.len() as u64, Some("mit"), false),
            )],
            serde_json::json!([]),
            Serving::Whole(body.clone()),
        );
        let fixture = Fixture::at(&hub);

        let error = download(&fixture, repo, file, &digest).unwrap_err_or_words(repo, file);
        assert!(
            error.contains("is not a name this client writes a path from")
                || error.contains("cannot be used safely")
                || error.contains("must use only"),
            "the name {repo} / {file} was refused in other words: {error}"
        );
        assert!(
            hub.requests().is_empty(),
            "a refused name still reached the hub: {repo} / {file}"
        );
        assert!(
            names_in(&fixture.service.inner.paths.models).is_empty(),
            "a refused name wrote into the models folder: {repo} / {file}"
        );
    }
}

/// The words of a refusal, for a loop that only needs them as text.
trait WordsOf {
    fn unwrap_err_or_words(self, repo: &str, file: &str) -> String;
}

impl WordsOf for Result<(Value, String), crate::product::ProductError> {
    fn unwrap_err_or_words(self, repo: &str, file: &str) -> String {
        match self {
            Ok((_, message)) => panic!("`{repo}` / `{file}` was accepted: {message}"),
            Err(error) => error.to_string(),
        }
    }
}

#[test]
fn a_file_above_the_size_limit_is_never_offered() {
    // The hub lists a 210 GiB file; this client will not write one, so the listing does not offer
    // it, and asking for it is the same refusal as asking for a file that is not there.
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    let error = download(&fixture, REPO, "Widget-7B-HUGE.gguf", &digest)
        .expect_err("a file above the limit is not downloadable here");
    let words = error.to_string();
    assert!(words.contains("is not a file of"), "{words}");
    assert!(words.contains("Widget-7B-HUGE.gguf"), "{words}");
    assert_eq!(
        hub.requests().len(),
        1,
        "the bytes of a refused file were asked for"
    );
}

#[test]
fn the_digest_the_caller_names_must_be_the_hubs_own() {
    // A digest of the wrong shape is refused before the hub is asked; a digest of the right shape
    // that is not the one the hub publishes ends the call, and no byte is asked for.
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);

    let short = download(&fixture, REPO, FILE, "e3b0c442").expect_err("a digest shape is required");
    assert!(
        short.to_string().contains("64 hexadecimal digits"),
        "{short}"
    );

    let other = "5555555555555555555555555555555555555555555555555555555555555555";
    let error = download(&fixture, REPO, FILE, other).expect_err("the hub's digest decides");
    let words = error.to_string();
    assert!(words.contains("published by the hub as SHA-256"), "{words}");
    assert!(words.contains("nothing was downloaded"), "{words}");
    assert!(
        hub.requests()
            .iter()
            .all(|seen| !seen.path.contains("/resolve/")),
        "the bytes were asked for after a digest that is not the hub's"
    );
    // A case-insensitive digest is the same digest: the hub writes lowercase, a caller may not.
    download(&fixture, REPO, FILE, &digest.to_uppercase())
        .expect("the hub's digest, in upper case, is the hub's digest");
}

#[test]
fn a_download_of_a_file_the_repository_does_not_have_is_refused_by_the_listing() {
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);

    let error = download(&fixture, REPO, "Widget-7B-absent.gguf", &digest).expect_err("not a file");
    let words = error.to_string();
    assert!(words.contains("is not a file of"), "{words}");
    assert!(words.contains("Widget-7B-absent.gguf"), "{words}");
    // The repository that is not there at all is named as the hub's 404.
    let error =
        download(&fixture, "acme-lab/no-such-gguf", FILE, &digest).expect_err("no such repository");
    assert!(error.to_string().contains("is not on the hub"), "{error}");
}

/// The file of the fixtures, in a subfolder of the repository.
const NESTED: &str = "UD-IQ4_XS/Widget-7B-Q4_K_M.gguf";

/// The hub's answer for `REPO` whose one file is `NESTED`.
fn nested_info(digest: &str, bytes: u64) -> Value {
    let mut info = repo_info(digest, bytes, Some("mit"), false);
    info["siblings"][2]["rfilename"] = Value::String(NESTED.to_owned());
    info
}

#[test]
fn a_file_in_a_subfolder_keeps_its_folder_and_leaves_no_staging_folder_behind() {
    let (body, digest) = weights(300 * 1024);
    let hub = FakeHub::start(
        vec![(REPO, nested_info(&digest, body.len() as u64))],
        serde_json::json!([]),
        Serving::Whole(body.clone()),
    );
    let fixture = Fixture::at(&hub);

    download(&fixture, REPO, NESTED, &digest).expect("the hub serves the nested file");

    let target = target_of(&fixture.service.inner.paths)
        .parent()
        .expect("the folder")
        .join("UD-IQ4_XS")
        .join(FILE);
    assert_eq!(
        std::fs::read(&target).expect("the file is in its folder"),
        body
    );
    assert!(
        names_in(&fixture.service.inner.paths.staging).is_empty(),
        "staging keeps folders of the finished job: {:?}",
        fixture.tree()
    );
}

#[test]
fn cancelling_a_file_in_a_subfolder_prunes_its_staging_folders() {
    let (body, digest) = weights(300 * 1024);
    let hub = FakeHub::start(
        vec![(REPO, nested_info(&digest, body.len() as u64))],
        serde_json::json!([]),
        Serving::Paced {
            first: 128 * 1024,
            body,
        },
    );
    let fixture = Fixture::at(&hub);
    let (job, service) = (fixture.job.clone(), fixture.service.clone());
    let running = std::thread::spawn(move || {
        service.run_action(
            ProductAction::DownloadModel {
                repo: REPO.to_owned(),
                file: NESTED.to_owned(),
                expected_sha256: digest,
                add: None,
                parts: Vec::new(),
            },
            &job,
        )
    });
    wait_until("the first bytes to be staged", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == 128 * 1024
    });
    fixture
        .service
        .cancel_job(fixture.job.id())
        .expect("the job is running");
    hub.release();

    running
        .join()
        .expect("the job ended")
        .expect_err("a cancelled download is not a success");

    let paths = &fixture.service.inner.paths;
    assert!(staged_parts(paths).is_empty(), "{:?}", fixture.tree());
    assert!(
        names_in(&paths.staging).is_empty(),
        "staging keeps folders of the cancelled job: {:?}",
        fixture.tree()
    );
    assert!(names_in(&paths.models).is_empty(), "{:?}", fixture.tree());
}
