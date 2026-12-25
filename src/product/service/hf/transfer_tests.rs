//! The safety of the transfer, after the security review of the first client: the token stays at the
//! hub's own origin, one file is never written by two downloads, the disk is asked before it is
//! filled, a server that cannot resume starts the file over, and a partial that is complete is
//! verified instead of destroyed. Every hub is a loopback one of `fake_hub_tests`; the CDN of a
//! test is a second loopback listener, so that "another origin" is a fact and not a story.

use super::download::SPACE_MARGIN_BYTES;
use super::fake_hub_tests::{
    CDN_PATH, FILE, FakeHub, Fixture, REPO, Serving, alt_weights, part_path, repo_info, seed_part,
    target_path, weights,
};
use crate::product::types::JobStage;
use crate::product::{ProductAction, ProductError};
use crate::testkit::{PATIENCE, wait_until};
use serde_json::{Value, json};

/// The canary of the token tests: shaped as a test token, never as a real one.
const CANARY: &str = "ib_test_6d98e192e0c830d32a001c71ac58d103";

/// The action of a download of the fixture's file.
fn action(digest: &str) -> ProductAction {
    ProductAction::DownloadModel {
        repo: REPO.to_owned(),
        file: FILE.to_owned(),
        expected_sha256: digest.to_owned(),
        add: None,
        parts: Vec::new(),
    }
}

/// A hub that serves `serving`, listing the fixture repository with `body`'s digest.
fn hub_serving(body: &[u8], digest: &str, serving: Serving) -> FakeHub {
    FakeHub::start(
        vec![(
            REPO,
            repo_info(digest, body.len() as u64, Some("mit"), false),
        )],
        json!([]),
        serving,
    )
}

/// The `resolve` calls a hub saw.
fn resolves(hub: &FakeHub) -> Vec<super::fake_hub_tests::Seen> {
    hub.requests()
        .into_iter()
        .filter(|seen| seen.path.contains("/resolve/"))
        .collect()
}

// ---- I1: the token goes to the hub's origin and to no other

#[test]
fn a_cdn_hop_on_another_origin_never_sees_the_token() {
    let (body, digest) = weights(64 * 1024);
    // The CDN is a second listener: another port is another origin.
    let cdn = FakeHub::start(vec![], json!([]), Serving::ViaCdn(body.clone()));
    let hub = hub_serving(
        &body,
        &digest,
        Serving::Redirect {
            location: format!(
                "http://127.0.0.1:{}{CDN_PATH}?sig=signed-policy",
                cdn.port()
            ),
        },
    );
    let fixture = Fixture::with_token(&hub, CANARY);

    fixture
        .run(action(&digest))
        .expect("the hub redirects to its CDN and the CDN serves the file");

    let cdn_calls = cdn.requests();
    assert!(!cdn_calls.is_empty(), "the CDN was never asked");
    for seen in &cdn_calls {
        assert!(
            seen.header("authorization").is_none(),
            "the token went to another origin: {seen:?}"
        );
    }
    // The hub itself was asked with the token, on the listing and on the resolve.
    let bearer = format!("Bearer {CANARY}");
    for seen in hub.requests() {
        assert_eq!(
            seen.header("authorization"),
            Some(bearer.as_str()),
            "{seen:?}"
        );
    }
    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file is there"),
        body
    );
}

#[test]
fn a_hop_that_stays_on_the_hubs_origin_keeps_the_token() {
    // The hub renames a repository with a relative redirect: same origin, same credential.
    let (body, digest) = weights(64 * 1024);
    let hub = hub_serving(&body, &digest, Serving::ViaCdn(body.clone()));
    let fixture = Fixture::with_token(&hub, CANARY);

    fixture
        .run(action(&digest))
        .expect("the hub serves the file");

    let calls = hub.requests();
    assert_eq!(calls.len(), 3, "listing, resolve, signed path: {calls:?}");
    let bearer = format!("Bearer {CANARY}");
    for seen in calls {
        assert_eq!(
            seen.header("authorization"),
            Some(bearer.as_str()),
            "{seen:?}"
        );
    }
}

// ---- I2: one download of one file at a time

/// Start the download of the fixture's file on its own thread, as `dispatch` does.
fn download_on_a_thread(
    fixture: &Fixture,
    digest: &str,
) -> std::thread::JoinHandle<Result<(Value, String), ProductError>> {
    let (service, job) = (fixture.service.clone(), fixture.job.clone());
    let action = action(digest);
    std::thread::spawn(move || service.run_action(action, &job))
}

#[test]
fn two_downloads_of_one_file_never_run_at_once() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(
        &body,
        &digest,
        Serving::Paced {
            first: 128 * 1024,
            body: body.clone(),
        },
    );
    let fixture = Fixture::at(&hub);
    let first = download_on_a_thread(&fixture, &digest);
    wait_until("the first bytes to be staged", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == 128 * 1024
    });
    let asked = hub.requests().len();

    // The double click: the same file again, and the same file under another spelling of its case.
    let second = fixture
        .service
        .inner
        .jobs
        .create("second", fixture.tmp.join("second.log"));
    for repo in [REPO, "ACME-LAB/WIDGET-7B-GGUF"] {
        let error = fixture
            .service
            .run_action(
                ProductAction::DownloadModel {
                    repo: repo.to_owned(),
                    file: FILE.to_owned(),
                    expected_sha256: digest.clone(),
                    add: None,
                    parts: Vec::new(),
                },
                &second,
            )
            .expect_err("the file is being downloaded already");
        let words = error.to_string();
        assert!(words.contains("already being downloaded"), "{words}");
        assert!(words.contains(FILE), "{words}");
    }
    assert_eq!(
        hub.requests().len(),
        asked,
        "the second download asked the hub"
    );

    hub.release();
    first
        .join()
        .expect("the first job ended")
        .expect("the first download finishes undisturbed");
    let paths = &fixture.service.inner.paths;
    assert_eq!(std::fs::read(target_path(paths)).expect("the file"), body);
    assert!(!part_path(paths, &digest).exists());
    assert_eq!(resolves(&hub).len(), 1, "one transfer, not two");

    // The claim ends with the job: the same file can be asked for again (and the name is taken).
    let again = fixture.run(action(&digest)).expect_err("the name is taken");
    assert!(again.to_string().contains("already exists"), "{again}");
}

// ---- I3: the disk is asked first

#[test]
fn a_download_that_does_not_fit_the_free_space_is_refused_before_the_first_byte() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::Whole(body.clone()));
    let fixture = Fixture::at(&hub).with_free_bytes(SPACE_MARGIN_BYTES / 2);

    let error = fixture
        .run(action(&digest))
        .expect_err("the file does not fit the disk");

    let words = error.to_string();
    assert!(words.contains("free space"), "{words}");
    assert!(words.contains(FILE), "{words}");
    assert!(words.contains("300.0 KiB"), "{words}");
    assert!(resolves(&hub).is_empty(), "bytes were asked for: {words}");
    let paths = &fixture.service.inner.paths;
    assert!(!part_path(paths, &digest).exists(), "a partial was left");
    assert!(!target_path(paths).exists());
}

#[test]
fn a_resume_asks_only_for_the_space_the_rest_needs() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::Whole(body.clone()));
    let rest = 200 * 1024;
    // One byte short of the rest and the margin: refused, and the partial is kept.
    let fixture = Fixture::at(&hub).with_free_bytes(SPACE_MARGIN_BYTES + rest - 1);
    seed_part(&fixture.service.inner.paths, &digest, &body[..100 * 1024]);
    let error = fixture
        .run(action(&digest))
        .expect_err("one byte short of the rest and the margin");
    assert!(error.to_string().contains("free space"), "{error}");
    let part = part_path(&fixture.service.inner.paths, &digest);
    assert_eq!(
        std::fs::metadata(&part).expect("the partial is kept").len(),
        100 * 1024
    );
    assert!(resolves(&hub).is_empty());

    // Exactly the rest and the margin: the transfer goes ahead.
    let fixture = Fixture::at(&hub).with_free_bytes(SPACE_MARGIN_BYTES + rest);
    seed_part(&fixture.service.inner.paths, &digest, &body[..100 * 1024]);
    fixture.run(action(&digest)).expect("the rest fits");
    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file"),
        body
    );
}

// ---- NEW-1: the free-space check counts the bytes the other running downloads expect

#[test]
fn the_space_check_counts_the_bytes_a_running_download_still_expects() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::Whole(body.clone()));
    // Room for this file's bytes and the reserve, and for nothing else.
    let fixture = Fixture::at(&hub).with_free_bytes(SPACE_MARGIN_BYTES + 300 * 1024);
    // Another download of this service is running, with 700 MiB of a big quant still to write. Its
    // bytes are not free, and the check that ignores them fills the disk to zero: two files that
    // each fit the disk do not both fit it.
    let running = fixture
        .service
        .inner
        .downloads
        .claim("acme-lab/widget-7b-gguf/Widget-7B-Q8_0.gguf")
        .expect("nobody holds that file");
    running.expect(700 * 1024 * 1024);

    let error = fixture
        .run(action(&digest))
        .expect_err("the running download's bytes are not free");
    let words = error.to_string();
    assert!(words.contains("free space"), "{words}");
    assert!(
        words.contains("700.0 MiB"),
        "the words do not name the running download: {words}"
    );
    assert!(resolves(&hub).is_empty(), "bytes were asked for: {words}");
    let paths = &fixture.service.inner.paths;
    assert!(!target_path(paths).exists(), "a refusal wrote the file");

    // The same download fits the moment the other one is over: the refusal is the claim, not the
    // size of this file.
    drop(running);
    fixture
        .run(action(&digest))
        .expect("the room is free again");
    assert_eq!(
        std::fs::read(target_path(paths)).expect("the file"),
        body,
        "the second attempt published the bytes"
    );
}

// ---- M4: a server that cannot resume starts the file over

#[test]
fn a_server_that_ignores_range_restarts_the_file() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::IgnoresRange(body.clone()));
    let fixture = Fixture::at(&hub);
    // The staged prefix is not even the file's own bytes: a restart must not keep any of it.
    let (other, _) = alt_weights(128 * 1024);
    seed_part(&fixture.service.inner.paths, &digest, &other);

    fixture
        .run(action(&digest))
        .expect("a plain 200 starts the file over and the digest decides");

    let calls = resolves(&hub);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].header("range"), Some("bytes=131072-"));
    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file"),
        body,
        "the old prefix survived the restart"
    );
}

#[test]
fn a_416_to_a_resume_starts_the_file_over() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::RangeRefused(body.clone()));
    let fixture = Fixture::at(&hub);
    seed_part(&fixture.service.inner.paths, &digest, &body[..100]);

    fixture
        .run(action(&digest))
        .expect("a refused range is a restart, not the end");

    let calls = resolves(&hub);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[1].header("range"), None);
    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file"),
        body
    );
}

// ---- M2: a partial that is complete is verified

#[test]
fn a_complete_partial_is_verified_and_published_without_a_transfer() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::Whole(body.clone()));
    let fixture = Fixture::at(&hub);
    seed_part(&fixture.service.inner.paths, &digest, &body);

    fixture
        .run(action(&digest))
        .expect("the bytes are all there and the digest is the hub's");

    assert!(resolves(&hub).is_empty(), "bytes were asked for again");
    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file"),
        body
    );
    assert!(!part_path(&fixture.service.inner.paths, &digest).exists());
}

#[test]
fn a_partial_longer_than_the_file_is_cut_back_and_the_file_starts_over() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::Whole(body.clone()));
    let fixture = Fixture::at(&hub);
    let longer = [body.clone(), vec![7u8; 4096]].concat();
    seed_part(&fixture.service.inner.paths, &digest, &longer);

    fixture
        .run(action(&digest))
        .expect("a longer partial is not a resume");

    let calls = resolves(&hub);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].header("range"), None);
    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file"),
        body
    );
}

// ---- M3: a link that keeps dropping, and keeps moving

#[test]
fn a_transfer_that_keeps_moving_is_not_given_up_on() {
    // Six rounds of 50 KiB: more than the four an idle link gets, each of them with progress.
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(
        &body,
        &digest,
        Serving::DropsEvery {
            chunk: 50 * 1024,
            body: body.clone(),
        },
    );
    let fixture = Fixture::at(&hub);

    fixture
        .run(action(&digest))
        .expect("every round moved forward, so none of them counts against the transfer");

    assert_eq!(resolves(&hub).len(), 6);
    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file"),
        body
    );
}

#[test]
fn a_transfer_that_stops_moving_keeps_its_partial_for_the_next_attempt() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(
        &body,
        &digest,
        Serving::DropsEvery {
            chunk: 0,
            body: body.clone(),
        },
    );
    let fixture = Fixture::at(&hub);
    seed_part(&fixture.service.inner.paths, &digest, &body[..100 * 1024]);

    let error = fixture
        .run(action(&digest))
        .expect_err("a link that gives nothing is given up on");

    let words = error.to_string();
    assert!(words.contains("ended early 4 times"), "{words}");
    assert!(
        words.contains("kept"),
        "the words do not say the partial is kept: {words}"
    );
    let part = part_path(&fixture.service.inner.paths, &digest);
    assert_eq!(
        std::fs::metadata(&part).expect("the partial is kept").len(),
        100 * 1024
    );
    assert_eq!(resolves(&hub).len(), 4);
}

#[test]
fn a_refusal_of_the_hub_keeps_the_partial_and_a_passing_one_is_asked_again() {
    for (status, asked) in [(429, 4), (503, 4), (403, 1), (401, 1)] {
        let (body, digest) = weights(300 * 1024);
        let words = "not now".to_owned();
        let hub = hub_serving(&body, &digest, Serving::Refused { status, words });
        let fixture = Fixture::at(&hub);
        seed_part(&fixture.service.inner.paths, &digest, &body[..100 * 1024]);

        fixture
            .run(action(&digest))
            .expect_err("the hub refuses the file");

        let part = part_path(&fixture.service.inner.paths, &digest);
        let kept = std::fs::metadata(&part).map(|part| part.len()).ok();
        assert_eq!(kept, Some(100 * 1024), "{status}");
        assert_eq!(resolves(&hub).len(), asked, "{status}");
    }
}

// ---- M5: a cancel is a cancel in every phase

#[test]
fn a_cancelled_job_publishes_nothing_even_with_every_byte_staged() {
    let (body, digest) = weights(300 * 1024);
    let hub = hub_serving(&body, &digest, Serving::Whole(body.clone()));
    let fixture = Fixture::at(&hub);
    seed_part(&fixture.service.inner.paths, &digest, &body);
    fixture
        .service
        .cancel_job(fixture.job.id())
        .expect("the job is known");

    let error = fixture
        .run(action(&digest))
        .expect_err("a cancelled job does not publish");

    assert_eq!(error.to_string(), "operation cancelled");
    assert!(!target_path(&fixture.service.inner.paths).exists());
    assert_ne!(fixture.snapshot().stage, JobStage::Publishing);
}

// ---- a split model

/// One job fetches every part, the file the engine is given last, and asked for again after it
/// stopped it passes over the part that is in place.
#[test]
fn a_split_model_is_one_download_and_a_second_one_goes_on_with_the_missing_part() {
    const OTHER: &str = "Widget-7B-Q4_K_M-00002-of-00002.gguf";
    let ((first, first_digest), (other, other_digest)) = (weights(64 * 1024), alt_weights(4096));
    let mut info = repo_info(&first_digest, first.len() as u64, Some("mit"), false);
    info["siblings"]
        .as_array_mut()
        .expect("a list")
        .push(json!({
            "rfilename": OTHER, "size": other.len(),
            "lfs": { "sha256": other_digest, "size": other.len() }
        }));
    let split = |mut action: ProductAction| {
        if let ProductAction::DownloadModel { parts, .. } = &mut action {
            parts.push(crate::product::DownloadPart {
                file: OTHER.to_owned(),
                expected_sha256: other_digest.clone(),
            });
        }
        action
    };
    let hub = FakeHub::start(
        vec![(REPO, info)],
        json!([]),
        Serving::ByPath(vec![
            (FILE.into(), first.clone()),
            (OTHER.into(), other.clone()),
        ]),
    );
    let fixture = Fixture::with_token(&hub, CANARY);
    let target = target_path(&fixture.service.inner.paths);

    fixture
        .run(split(action(&first_digest)))
        .expect("both parts");
    assert_eq!(std::fs::read(&target).expect("the first part"), first);
    assert_eq!(
        std::fs::read(target.with_file_name(OTHER)).expect("the other part"),
        other
    );
    let order: Vec<bool> = resolves(&hub)
        .iter()
        .map(|seen| seen.path.ends_with(OTHER))
        .collect();
    assert_eq!(order, [true, false], "the first part is in place last");

    std::fs::remove_file(&target).expect("the first part never came");
    fixture.run(split(action(&first_digest))).expect("the rest");
    assert_eq!(
        resolves(&hub).len(),
        3,
        "the other part is not fetched again"
    );
}
