//! The listing of a repository: what the hub publishes about its files, the licence rule, the
//! digest rule, and the quant a machine fits. The hub is the loopback one of `fake_hub_tests`; the
//! machine of a fit is a number the test states, never the host the test runs on.

use super::Endpoint;
use super::Hub;
use super::fake_hub_tests::{AcceptAll, FakeHub, REPO, Serving, repo_info, weights};
use super::files::RepoFiles;
use crate::credentials::Keyring;
use crate::testkit::TempDir;
use serde_json::json;
use std::sync::Arc;

/// The hub at a test's loopback, with no token in its keyring.
fn hub_at(port: u16) -> Hub {
    Hub::open(&empty_keyring(), &Endpoint::loopback(port)).expect("a hub on the loopback")
}

/// A keyring that answers "there is no such credential" for every name.
fn empty_keyring() -> Keyring {
    crate::testkit::credentials::StandInSource::storing(&[]).keyring()
}

/// The listing of the fixture repository, read from a hub that serves `bytes` as its file.
fn listed(bytes: usize, licence: Option<&str>, gated: bool) -> (FakeHub, RepoFiles) {
    let (body, digest) = weights(bytes);
    let hub = FakeHub::start(
        vec![(REPO, repo_info(&digest, bytes as u64, licence, gated))],
        json!([]),
        Serving::Whole(body),
    );
    let files = RepoFiles::list(&hub_at(hub.port()), REPO)
        .unwrap_or_else(|error| panic!("{}", crate::testkit::error_chain(&error)));
    (hub, files)
}

#[test]
fn the_hub_listing_is_read_as_quant_size_and_sha256() {
    let (_hub, files) = listed(4096, Some("mit"), false);
    assert_eq!(files.repo, REPO);
    assert!(!files.gated);
    assert_eq!(files.licence.as_deref(), Some("mit"));
    let paths = files
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        [
            // Smallest first, and no README, no `.gitattributes`: only the weights.
            "Widget-7B-no-digest.gguf",
            "Widget-7B-Q4_K_M.gguf",
            "Widget-7B-plain.gguf",
            "Widget-7B-Q8_0.gguf",
            "Widget-7B-BF16.gguf",
        ],
        "{paths:?}"
    );
    let chosen = files
        .file("Widget-7B-Q4_K_M.gguf")
        .expect("the file is listed");
    assert_eq!(chosen.quant.as_deref(), Some("Q4_K_M"));
    assert_eq!(chosen.bytes, 4096);
    assert_eq!(
        chosen.sha256.as_deref(),
        Some(&files.checksum_or("Widget-7B-Q4_K_M.gguf", None).unwrap()[..]),
        "the published digest is the one the client reports"
    );
    assert_eq!(
        files.file("Widget-7B-plain.gguf").unwrap().quant,
        None,
        "a name that states no quant is listed without one"
    );
    assert_eq!(
        files.file("Widget-7B-no-digest.gguf").unwrap().sha256,
        None,
        "a file the hub gives no SHA-256 for is listed as having none"
    );
}

#[test]
fn a_licence_that_is_not_recorded_blocks_the_download_with_words() {
    let (_hub, files) = listed(4096, None, false);
    let error = files.require_licence().unwrap_err();
    let words = error.to_string();
    assert!(words.contains("records no licence"), "{words}");
    assert!(words.contains(REPO), "{words}");
    assert!(words.contains("will not download it"), "{words}");
}

#[test]
fn a_licence_is_read_from_the_card_and_from_a_tag() {
    // The card states one word.
    let card: serde_json::Value = json!({"cardData": {"license": "afl-3.0"}, "siblings": []});
    assert_eq!(licence_of(&card).as_deref(), Some("afl-3.0"));
    // A card that lists two: the first is the one stated.
    let many: serde_json::Value =
        json!({"cardData": {"license": ["mit", "apache-2.0"]}, "siblings": []});
    assert_eq!(licence_of(&many).as_deref(), Some("mit"));
    // No card, and a tag: the tag's word.
    let tag: serde_json::Value = json!({"tags": ["gguf", "license:llama3.2"], "siblings": []});
    assert_eq!(licence_of(&tag).as_deref(), Some("llama3.2"));
    // Neither: no licence, and a download that asks for it is blocked.
    let none: serde_json::Value = json!({"tags": ["gguf"], "siblings": []});
    assert_eq!(licence_of(&none), None);
    let card_none: serde_json::Value =
        json!({"cardData": {"license": null}, "tags": [], "siblings": []});
    assert_eq!(licence_of(&card_none), None);
}

/// The licence of one hub answer, as the listing reads it.
fn licence_of(answer: &serde_json::Value) -> Option<String> {
    let tmp = TempDir::new("hf-licence");
    let hub = FakeHub::start(
        vec![(REPO, answer.clone())],
        json!([]),
        Serving::Whole(Vec::new()),
    );
    let files = RepoFiles::list(&hub_at(hub.port()), REPO).expect("the hub answers the listing");
    let _ = tmp;
    files.licence
}

#[test]
fn a_file_with_no_published_digest_is_refused_with_words() {
    let (_hub, files) = listed(4096, Some("mit"), false);
    let error = files
        .checksum_or("Widget-7B-no-digest.gguf", None)
        .unwrap_err();
    let words = error.to_string();
    assert!(words.contains("publishes no SHA-256"), "{words}");
    assert!(words.contains("cannot be verified"), "{words}");
    assert!(words.contains("Widget-7B-no-digest.gguf"), "{words}");
    // A file the repository does not have is named as such.
    let missing = files
        .checksum_or("Widget-7B-absent.gguf", None)
        .unwrap_err();
    assert!(
        missing.to_string().contains("is not a file of"),
        "{missing}"
    );
}

#[test]
fn a_gated_repo_without_a_token_says_so() {
    // The repository's own answer says it is gated, and the keyring holds no token: the refusal is
    // the words of the door, naming the credential to store.
    let (_hub, files) = listed(4096, Some("llama3.2"), true);
    assert!(files.gated, "the listing reads the hub's `manual`");
    let tmp = TempDir::new("hf-gated");
    let service = crate::product::ProductService::open_with_validator(
        crate::product::ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap()
    .with_keyring(empty_keyring())
    .with_hub_endpoint(_hub.port());
    let job = service.inner.jobs.create("gated", tmp.join("job.log"));
    let (body, digest) = weights(4096);
    let _ = body;
    let error = service
        .run_action(
            crate::product::ProductAction::DownloadModel {
                repo: REPO.to_owned(),
                file: "Widget-7B-Q4_K_M.gguf".to_owned(),
                expected_sha256: digest,
                add: None,
                parts: Vec::new(),
            },
            &job,
        )
        .expect_err("a gated repository is not served to a request with no token");
    let words = error.to_string();
    assert!(words.contains("is gated"), "{words}");
    assert!(words.contains("huggingface-token"), "{words}");
    assert!(words.contains(REPO), "{words}");
    // The bytes were never asked for: the hub saw only listings of the repository (the fixture read
    // it once, the download asks the hub again), and no resolve.
    let paths = _hub
        .requests()
        .iter()
        .map(|seen| seen.path.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        [format!("/api/models/{REPO}"), format!("/api/models/{REPO}")],
        "{paths:?}"
    );
}

#[test]
fn native_qwen4_setup_can_fetch_its_sidecars_without_offering_them_as_models() {
    let (body, digest) = weights(64);
    let mut info = repo_info(&digest, 64, Some("apache-2.0"), false);
    let pack = "Qwen4-35B-A3B-Compact.strata";
    let ple = "Qwen4-35B-A3B-PLE-Q4.gguf";
    let mtp = crate::backends::strata_qwen4::MTP_FILE;
    let lora = "lora/Qwen4-35B-A3B-Uncensored-Heretic-LoRA.gguf";
    let side_table = "ple-Qwen4-35B-A3B-Uncensored-Q4_0.gguf";
    info["siblings"] = json!([pack, ple, mtp, lora, side_table].map(|file| json!({
        "rfilename": file, "size": 64, "lfs": { "size": 64, "sha256": digest }
    })));
    let hub = FakeHub::start(vec![(REPO, info)], json!([]), Serving::Whole(body));
    let files = RepoFiles::list(&hub_at(hub.port()), REPO).expect("native pack listing");
    for name in [pack, ple, mtp] {
        assert_eq!(
            files.checksum_or(name, None).expect("published hash"),
            digest
        );
    }
    assert_eq!(
        files.file(pack).unwrap().role,
        super::files::FileRole::Model
    );
    for sidecar in [ple, lora, side_table] {
        assert_eq!(
            files.file(sidecar).unwrap().role,
            super::files::FileRole::Helper
        );
    }
    assert!(!files.files.iter().any(|entry| entry.path == mtp));
}
