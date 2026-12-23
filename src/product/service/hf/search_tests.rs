//! The search: the listing a synthetic hub answers with, what the client sends to ask, and the
//! pages of the answer a window reads. The hub is the loopback one; the machine is a card the test
//! states. Nothing here touches the network, and every repository name is invented.

use super::fake_hub_tests::{FakeHub, Fixture, REPO, Serving, repo_info, search_value, weights};
use crate::product::ProductAction;
use crate::sync::LockExt;
use serde_json::Value;

/// The hub of a search: the fixture repository answers for its files, and its gated neighbour does
/// not answer at all.
fn hub_for_search(bytes: usize) -> FakeHub {
    let (body, digest) = weights(bytes);
    FakeHub::start(
        vec![(REPO, repo_info(&digest, bytes as u64, Some("mit"), false))],
        search_value(),
        Serving::Whole(body),
    )
}

fn search(fixture: &Fixture, query: &str) -> Value {
    fixture
        .run(ProductAction::SearchModels {
            query: query.to_owned(),
        })
        .expect("the hub answers the search")
        .0
}

#[test]
fn search_parses_a_synthetic_hub_listing() {
    let hub = hub_for_search(4096);
    let fixture = Fixture::at(&hub);
    fixture.set_gpu("Widget GPU", 24_576);

    let answer = search(&fixture, "widget 7b");

    // What the client asked, and in what order.
    let calls = hub
        .requests()
        .iter()
        .map(|seen| (seen.method.clone(), seen.path.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        calls,
        vec![
            // One question for the format of each engine.
            ("GET".to_owned(), "/api/models".to_owned()),
            ("GET".to_owned(), "/api/models".to_owned()),
            ("GET".to_owned(), "/api/models".to_owned()),
            ("GET".to_owned(), "/api/models".to_owned()),
            ("GET".to_owned(), format!("/api/models/{REPO}")),
            (
                "GET".to_owned(),
                "/api/models/acme-lab/gated-7b-gguf".to_owned()
            ),
        ],
        "{calls:?}"
    );
    let request = &hub.requests()[0];
    for pair in [
        "search=widget",
        "filter=gguf",
        "sort=trendingScore",
        "direction=-1",
        "limit=12",
    ] {
        assert!(
            request.query.contains(pair),
            "the search asks without {pair}: {}",
            request.query
        );
    }
    assert!(
        request.query.contains("widget+7b") || request.query.contains("widget%207b"),
        "the words of the query are not carried: {}",
        request.query
    );
    assert!(
        request.header("authorization").is_none(),
        "a search sends no token",
    );

    // The answer, as a window reads it.
    assert_eq!(answer["query"], "widget 7b");
    assert_eq!(answer["token_credential"], "huggingface-token");
    let repos = answer["repos"].as_array().expect("a list of repositories");
    assert_eq!(repos.len(), 2, "{repos:?}");
    let first = &repos[0];
    assert_eq!(first["repo"], REPO);
    assert_eq!(first["downloads"], 12_345);
    assert_eq!(first["likes"], 67);
    assert_eq!(first["gated"], false);
    assert_eq!(first["licence"], "mit");
    assert_eq!(first["note"], Value::Null);
    let files = first["files"]
        .as_array()
        .expect("the files of the repository");
    assert_eq!(files.len(), 5, "{files:?}");
    assert_eq!(files[0]["path"], "Widget-7B-no-digest.gguf");
    assert_eq!(files[0]["bytes"], 1000);
    assert_eq!(files[0]["sha256"], Value::Null);
    let quantised = files
        .iter()
        .find(|file| file["quant"] == "Q4_K_M")
        .expect("the fixture's quantisation is listed");
    assert_eq!(quantised["bytes"], 4096);
    assert_eq!(
        quantised["sha256"].as_str().expect("a digest").len(),
        64,
        "the published digest travels with the file"
    );
    // The fit of this machine, with the words that state it.
    let fit = &first["fit"];
    assert_eq!(fit["chosen"]["quant"], "BF16", "{fit}");
    assert!(
        fit["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("Widget GPU"),
        "{fit}"
    );
}

#[test]
fn a_repository_that_will_not_answer_stays_listed_with_its_note() {
    let hub = hub_for_search(4096);
    let fixture = Fixture::at(&hub);
    fixture.set_gpu("Widget GPU", 24_576);

    let answer = search(&fixture, "widget");
    let gated = &answer["repos"][1];

    // The hub's own search words about it are kept: gated, its downloads, and its licence tag.
    assert_eq!(gated["repo"], "acme-lab/gated-7b-gguf");
    assert_eq!(gated["gated"], true);
    assert_eq!(gated["downloads"], 7);
    assert_eq!(gated["licence"], "llama3");
    assert_eq!(gated["files"].as_array().expect("a list").len(), 0);
    let note = gated["note"].as_str().expect("the note says what happened");
    assert!(
        note.contains("not on the hub") || note.contains("404"),
        "the note is the hub's refusal: {note}"
    );
    // A page that says which repository it could not read is not a search that failed.
    assert_eq!(answer["repos"].as_array().expect("two rows").len(), 2);
}

#[test]
fn a_search_writes_nothing_and_asks_for_no_bytes() {
    let hub = hub_for_search(4096);
    let fixture = Fixture::at(&hub);
    let before = fixture.tree();

    let answer = search(&fixture, "widget");
    assert_eq!(answer["repos"].as_array().expect("a page").len(), 2);

    // No weights, no catalog made by the search: the tree is the tree of an opened service.
    assert_eq!(fixture.tree(), before, "the search wrote a file");
    let paths = hub
        .requests()
        .iter()
        .map(|seen| seen.path.clone())
        .collect::<Vec<_>>();
    assert!(
        !paths.iter().any(|path| path.contains("/resolve/")),
        "a search asked for bytes: {paths:?}"
    );
}

#[test]
fn a_search_needs_a_word_and_a_short_one() {
    let hub = hub_for_search(64);
    let fixture = Fixture::at(&hub);

    for (query, want) in [
        ("", "needs a word"),
        ("    ", "needs a word"),
        ("with\ta\ttab", "no control character"),
        (&"w".repeat(200), "at most 128 characters"),
    ] {
        let error = fixture
            .run(ProductAction::SearchModels {
                query: query.to_owned(),
            })
            .expect_err("a query a person must fix is refused");
        assert!(error.to_string().contains(want), "{want} missing: {error}");
    }
    // A query is trimmed, not cut: `widget ` is asked as `widget`.
    let answer = search(&fixture, "  widget  ");
    assert_eq!(answer["query"], "widget");
}

#[test]
fn the_fit_is_offered_only_where_the_machine_states_its_memory() {
    let hub = hub_for_search(4096);
    let fixture = Fixture::at(&hub);
    // No card, no host memory: the service's own inventory is the machine's, and a test host has
    // both, so this asserts the shape of the answer for a machine that states nothing.
    {
        let mut snapshot = fixture.service.inner.snapshot.lock_recover();
        snapshot.hardware = Default::default();
    }

    let answer = search(&fixture, "widget");
    assert_eq!(
        answer["repos"][0]["fit"],
        Value::Null,
        "a machine that states no memory gets no fit"
    );
    assert!(
        answer["repos"][0]["files"].as_array().expect("files").len() == 5,
        "the files are listed either way"
    );
}

/// A model the hub files under another task than text says so, so a window does not offer
/// a voice or an embedding model as one that fits; a text model, or one filed under none, names none.
#[test]
fn a_model_of_another_task_names_it() {
    let hub = hub_for_search(4096);
    let fixture = Fixture::at(&hub);
    fixture.set_gpu("Widget GPU", 24_576);

    let answer = search(&fixture, "widget 7b");

    assert_eq!(answer["repos"][0]["task"], Value::Null);
    assert_eq!(answer["repos"][1]["task"], "text-to-speech");
}

#[test]
fn a_full_repository_opens_its_native_models_without_filtering_by_gguf_or_guessing_their_fit() {
    let (body, digest) = weights(64);
    let mut info = repo_info(&digest, 64, Some("apache-2.0"), false);
    info["likes"] = 23.into();
    info["siblings"] = serde_json::json!([
        { "rfilename": "Widget.basalt", "size": 64, "lfs": {"size": 64, "sha256": digest } },
        { "rfilename": "Widget.ninfer", "size": 65, "lfs": {"size": 65, "sha256": digest } }
    ]);
    let hub = FakeHub::start(
        vec![(REPO, info)],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    fixture.set_gpu("Widget GPU", 24_576);
    let answer = search(&fixture, REPO);
    let hit = &answer["repos"][0];
    assert_eq!(hub.requests().len(), 1);
    assert_eq!(hit["repo"], REPO);
    assert_eq!(hit["likes"], 23);
    assert_eq!(hit["fit"], Value::Null);
    assert_eq!(hit["files"][0]["path"], "Widget.basalt");
    assert_eq!(hit["files"][1]["path"], "Widget.ninfer");
}
