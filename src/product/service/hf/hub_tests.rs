//! The guard of the model client: which hosts a request may reach, which words a refusal is
//! allowed to speak, and what the token door answers. Everything here runs against a URL, a keyring
//! table, or the loopback hub of `fake_hub_tests`: no call leaves the machine, and every repository
//! name is invented.

use super::fake_hub_tests::{AcceptAll, FakeHub, REPO, Serving, repo_info, search_value};
use super::{Endpoint, TOKEN_CREDENTIAL, read_token};
use crate::credentials::{CredentialError, CredentialSource, Keyring};
use crate::product::types::JobStatus;
use crate::product::{ProductAction, ProductPaths, ProductService};
use crate::testkit::TempDir;
use std::sync::Arc;

/// A keyring that refuses: the store could not be asked at all.
struct Refusing;

impl CredentialSource for Refusing {
    fn read(&self, name: &str) -> Result<String, CredentialError> {
        Err(CredentialError::Unreadable {
            name: name.to_owned(),
            detail: "the keyring is locked".to_owned(),
        })
    }
}

/// A keyring table that answers, for the two questions the door asks.
struct Table(Vec<(&'static str, &'static str)>);

impl CredentialSource for Table {
    fn read(&self, name: &str) -> Result<String, CredentialError> {
        self.0
            .iter()
            .find(|(stored, _)| *stored == name)
            .map(|(_, value)| (*value).to_owned())
            .ok_or_else(|| CredentialError::Missing {
                name: name.to_owned(),
            })
    }
}

fn url(text: &str) -> reqwest::Url {
    reqwest::Url::parse(text).unwrap_or_else(|error| panic!("{text} is not a URL: {error}"))
}

#[test]
fn a_test_endpoint_reaches_the_loopback_only() {
    let local = Endpoint::loopback(4317);
    for allowed in [
        "http://127.0.0.1:4317/api/models",
        "http://localhost:4317/acme-lab/widget/resolve/main/w.gguf",
        // The hub's redirect is an HTTPS-shaped URL; on a test endpoint it may be the loopback's.
        "https://127.0.0.1:4317/cdn/bytes",
    ] {
        assert!(local.allows(&url(allowed)), "{allowed}");
    }
    for refused in [
        // A loopback address with no port is not the hub the test stood.
        "http://127.0.0.1/api/models",
        // A host that is not the loopback, on either scheme, is out of the test endpoint's world:
        // this is the case the production guard refuses for the real hub too.
        "http://198.51.100.7:4317/api/models",
        "http://example.invalid:4317/api/models",
        "https://evil.invalid/cdn/bytes",
        "https://huggingface.co/api/models",
    ] {
        assert!(!local.allows(&url(refused)), "{refused}");
    }
}

#[test]
fn only_https_hosts_on_the_allowlist_are_contacted() {
    // The loopback hub, asked for over **plain HTTP** through the production rule: the guard stops
    // the call, and the hub standing there sees no request at all. `install` of a runtime is proven
    // the same way in `archive::download_tests`.
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(
                "0000000000000000000000000000000000000000000000000000000000000000",
                10,
                Some("mit"),
                false,
            ),
        )],
        search_value(),
        Serving::Whole(b"bytes".to_vec()),
    );
    let tmp = TempDir::new("hf-guard");
    let service = ProductService::open_with_validator(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap()
    // no token stored: the real keyring is the person's, and a test process is refused it
    .with_keyring(Keyring::standing_in(Arc::new(Table(vec![]))))
    .with_hub_base(&format!("http://127.0.0.1:{}", hub.port()));
    let job = service.inner.jobs.create("guard", tmp.join("job.log"));

    let error = service
        .run_action(
            ProductAction::SearchModels {
                query: "widget".into(),
            },
            &job,
        )
        .expect_err("a plain-HTTP hub endpoint is refused");

    assert!(
        error
            .to_string()
            .contains("only the Hugging Face hosts over HTTPS"),
        "{error}"
    );
    assert!(
        hub.requests().is_empty(),
        "the guard let a request out: {:?}",
        hub.requests()
            .iter()
            .map(|seen| seen.address())
            .collect::<Vec<_>>()
    );
    // The job had reported the search it was making before the guard stopped it, and a *dispatched*
    // job of the same refusal carries the words: the door is the service's, not only this call's.
    let row = service
        .inner
        .jobs
        .snapshots()
        .into_iter()
        .find(|row| row.id == job.id())
        .expect("the job is in the store");
    assert_eq!(
        row.message, "Searching Hugging Face for `widget`",
        "the job says what it was doing: {row:?}"
    );
    // And a job the service dispatched carries the same words as its failure, where a window reads them.
    let id = service
        .dispatch(ProductAction::SearchModels {
            query: "widget".into(),
        })
        .expect("the job starts");
    let row = crate::testkit::wait_for(
        "the dispatched search to end",
        crate::testkit::PATIENCE,
        || {
            service
                .snapshot()
                .jobs
                .into_iter()
                .find(|row| row.id == id)
                .filter(|row| row.status == JobStatus::Failed)
        },
    );
    assert_eq!(
        row.error.as_deref(),
        Some(error.to_string().as_str()),
        "{row:?}"
    );
    assert_eq!(
        Endpoint::hub().target(&url("https://huggingface.co/api/models")),
        "huggingface.co/api/models"
    );
}

#[test]
fn a_keyring_that_could_not_be_asked_is_not_read_as_no_token() {
    // The store's own "there is none" is the public world: no token, and a search goes ahead.
    let missing = Keyring::standing_in(Arc::new(Table(vec![])));
    assert!(read_token(&missing).unwrap().is_none());
    // A store that refused is a refusal, in the store's words, and names no value.
    let locked = Keyring::standing_in(Arc::new(Refusing));
    let error = read_token(&locked).unwrap_err();
    assert!(
        matches!(&error, super::HfError::CredentialUnreadable { name, detail }
            if name == TOKEN_CREDENTIAL && detail.contains("locked")),
        "{error}"
    );
    // The value of a token that is there is read, and is not in the words of its own debug form.
    let stored = Keyring::standing_in(Arc::new(Table(vec![(TOKEN_CREDENTIAL, "ib_test_stored")])));
    let token = read_token(&stored).unwrap().expect("a token");
    assert_eq!(token.secret(), "ib_test_stored");
    assert!(!format!("{token:?}").contains("ib_test_stored"));
}
