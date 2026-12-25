//! The doors in front of the hub's words, after the security review of the first client: an id the
//! hub made up never becomes a path, a keyring that cannot be read does not stop a public search or
//! a public download, a cancel ends a search, a partial of an older version of a file is not
//! resumed, and the bytes are asked at the commit the listing named.

use super::fake_hub_tests::{
    COMMIT, FILE, FakeHub, Fixture, REPO, Serving, part_path, repo_info, search_value, seed_part,
    staged_parts, target_path, weights,
};
use crate::credentials::{CredentialError, CredentialSource, Keyring};
use crate::product::ProductAction;
use serde_json::{Value, json};
use std::sync::Arc;

/// A keyring that refuses: the store could not be asked at all.
struct Locked;

impl CredentialSource for Locked {
    fn read(&self, name: &str) -> Result<String, CredentialError> {
        Err(CredentialError::Unreadable {
            name: name.to_owned(),
            detail: "the keyring is locked".to_owned(),
        })
    }
}

fn locked() -> Keyring {
    Keyring::standing_in(Arc::new(Locked))
}

fn search(fixture: &Fixture) -> Result<(Value, String), crate::product::ProductError> {
    fixture.run(ProductAction::SearchModels {
        query: "widget".to_owned(),
    })
}

fn download(
    fixture: &Fixture,
    digest: &str,
) -> Result<(Value, String), crate::product::ProductError> {
    fixture.run(ProductAction::DownloadModel {
        repo: REPO.to_owned(),
        file: FILE.to_owned(),
        expected_sha256: digest.to_owned(),
        add: None,
        parts: Vec::new(),
    })
}

#[test]
fn an_id_the_hub_made_up_is_never_asked_for() {
    let (body, digest) = weights(4096);
    let mut hits = search_value();
    for id in [
        "../../etc/passwd",
        "acme-lab/widget?x=1#frag",
        "acme-lab/a/b",
        "nul/widget",
        "acme-lab/wid get",
    ] {
        hits.as_array_mut().expect("an array").push(json!({
            "id": id, "downloads": 1, "likes": 1, "gated": false, "tags": ["gguf"]
        }));
    }
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        hits,
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);

    let (answer, _) = search(&fixture).expect("the search answers");

    let repos = answer["repos"].as_array().expect("repos");
    let ids = repos
        .iter()
        .map(|repo| repo["repo"].as_str().unwrap_or_default())
        .collect::<Vec<_>>();
    assert_eq!(ids, [REPO, "acme-lab/gated-7b-gguf"], "{ids:?}");
    let asked = hub
        .requests()
        .iter()
        .map(|seen| seen.path.clone())
        .collect::<Vec<_>>();
    assert!(
        asked
            .iter()
            .all(|path| path == "/api/models" || path.starts_with("/api/models/acme-lab/")),
        "{asked:?}"
    );
    assert!(
        asked
            .iter()
            .all(|path| !path.contains("..") && !path.contains("passwd")),
        "{asked:?}"
    );
}

#[test]
fn a_keyring_that_cannot_be_read_does_not_stop_a_public_search_and_says_so() {
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        search_value(),
        Serving::Whole(body),
    );
    let fixture = Fixture::with_keyring(&hub, locked());

    let (answer, _) = search(&fixture).expect("a public search needs no token");

    assert_eq!(answer["repos"][0]["repo"], REPO);
    let note = answer["token_note"]
        .as_str()
        .expect("a note about the token");
    assert!(
        note.contains("huggingface-token") && note.contains("locked"),
        "{note}"
    );
    assert!(
        hub.requests()
            .iter()
            .all(|seen| seen.header("authorization").is_none())
    );
    // A keyring that answers leaves no note.
    let fine = Fixture::at(&hub);
    assert_eq!(
        search(&fine).expect("a search").0["token_note"],
        Value::Null
    );
}

#[test]
fn a_public_download_goes_ahead_when_the_keyring_cannot_be_read() {
    let (body, digest) = weights(64 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        json!([]),
        Serving::Whole(body.clone()),
    );
    let fixture = Fixture::with_keyring(&hub, locked());

    download(&fixture, &digest).expect("a public repository needs no token");

    assert_eq!(
        std::fs::read(target_path(&fixture.service.inner.paths)).expect("the file"),
        body
    );
}

#[test]
fn a_gated_repository_and_a_keyring_that_cannot_be_read_say_what_is_wrong() {
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), true),
        )],
        json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::with_keyring(&hub, locked());

    let error = download(&fixture, &digest).expect_err("a gated repository needs the token");

    let words = error.to_string();
    assert!(
        words.contains("could not be read") && words.contains("locked"),
        "{words}"
    );
    assert!(
        !words.contains("Store the credential"),
        "a stored token was told to be stored: {words}"
    );
    assert!(
        hub.requests()
            .iter()
            .all(|seen| !seen.path.contains("/resolve/"))
    );
}

#[test]
fn a_cancelled_search_ends_instead_of_listing_every_repository_as_unreadable() {
    let (body, digest) = weights(4096);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        search_value(),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    fixture
        .service
        .cancel_job(fixture.job.id())
        .expect("the job is known");

    let error = search(&fixture).expect_err("a cancelled search is not an answer");

    assert_eq!(error.to_string(), "operation cancelled");
    assert!(
        hub.requests().is_empty(),
        "the hub was asked after the cancel"
    );
}

#[test]
fn a_partial_of_an_older_version_is_cleared_and_never_resumed() {
    let (body, digest) = weights(64 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        json!([]),
        Serving::Whole(body.clone()),
    );
    let fixture = Fixture::at(&hub);
    let paths = &fixture.service.inner.paths;
    let older = "ffffffffffffffff0000000000000000ffffffffffffffff0000000000000000";
    seed_part(paths, older, &body[..1000]);
    assert_eq!(staged_parts(paths).len(), 1);

    download(&fixture, &digest).expect("the file arrives whole");

    assert!(
        !part_path(paths, older).exists(),
        "the older version's partial stayed"
    );
    assert!(staged_parts(paths).is_empty());
    let resolve = hub
        .requests()
        .into_iter()
        .find(|seen| seen.path.contains("/resolve/"))
        .expect("a resolve");
    assert_eq!(
        resolve.header("range"),
        None,
        "an older version's bytes were resumed"
    );
}

#[test]
fn the_bytes_are_asked_at_the_commit_the_listing_named_and_at_main_without_one() {
    let (body, digest) = weights(4096);
    let mut info = repo_info(&digest, body.len() as u64, Some("mit"), false);
    let hub = FakeHub::start(
        vec![(REPO, info.clone())],
        json!([]),
        Serving::Whole(body.clone()),
    );
    let fixture = Fixture::at(&hub);
    download(&fixture, &digest).expect("a download");
    let paths = hub
        .requests()
        .iter()
        .map(|seen| seen.path.clone())
        .collect::<Vec<_>>();
    assert!(
        paths.contains(&format!("/acme-lab/widget-7b-gguf/resolve/{COMMIT}/{FILE}")),
        "{paths:?}"
    );

    info.as_object_mut().expect("an object").remove("sha");
    let hub = FakeHub::start(vec![(REPO, info)], json!([]), Serving::Whole(body));
    let fixture = Fixture::at(&hub);
    download(&fixture, &digest).expect("a download without a commit");
    let paths = hub
        .requests()
        .iter()
        .map(|seen| seen.path.clone())
        .collect::<Vec<_>>();
    assert!(
        paths.contains(&format!("/acme-lab/widget-7b-gguf/resolve/main/{FILE}")),
        "{paths:?}"
    );
}
