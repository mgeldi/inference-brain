//! The Credentials read: which names the product uses and what the store says of each, by name.
//! The keyring is a fake `secret-tool` of the test's thread; the real one is never reached.

use super::credentials::{CredentialEntry, KeyringState, known_names, view_of};
use crate::credentials::Presence;
use crate::product::ModelSummary;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;

fn model(key: &str, fields: Value) -> ModelSummary {
    ModelSummary {
        key: key.to_owned(),
        display_name: key.to_owned(),
        backend: "llama.cpp".to_owned(),
        runtime_id: "llama".to_owned(),
        artifact: String::new(),
        model_ref: None,
        context: 4096,
        available: true,
        artifact_modified_ms: None,
        file_fault: None,
        fault_detail: None,
        vision: None,
        files: Vec::new(),
        fields,
    }
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn the_names_are_the_hugging_face_token_and_the_markers_of_the_models_env() {
    let models = [
        model(
            "a",
            json!({"env": ["HF_TOKEN=@credential:hub", "PLAIN=1", "TWO=@credential:one;@credential:two"]}),
        ),
        model(
            "b",
            json!({"env": ["OTHER=@credential:hub"], "alias": "@credential:not-an-env"}),
        ),
        model("c", json!({})),
    ];

    assert_eq!(
        known_names(&models),
        names(&["hub", "huggingface-token", "one", "two"]),
        "listed once, sorted, and only from env"
    );
}

#[test]
fn the_gateway_token_is_never_listed_and_a_name_that_cannot_be_one_is_skipped() {
    let long = format!("X=@credential:{}", "a".repeat(129));
    let models = [model(
        "a",
        json!({"env": [
            "T=@credential:gateway-token", "U=@credential:Gateway-Token",
            "V=@credential:", "W=@credential:...", long, "OK=@credential:fine.name_1-2"
        ]}),
    )];

    assert_eq!(
        known_names(&models),
        names(&["fine.name_1-2", "huggingface-token"])
    );
}

#[test]
fn a_store_that_answers_gives_a_yes_or_a_no_for_every_name() {
    let asked = RefCell::new(Vec::new());

    let view = view_of(&names(&["a", "b"]), |name| {
        asked.borrow_mut().push(name.to_owned());
        if name == "a" {
            Presence::Stored
        } else {
            Presence::NotStored
        }
    });

    assert_eq!(view.keyring, KeyringState::Available);
    assert_eq!(
        view.entries,
        [
            CredentialEntry {
                name: "a".into(),
                stored: Some(true)
            },
            CredentialEntry {
                name: "b".into(),
                stored: Some(false)
            },
        ]
    );
    assert_eq!(*asked.borrow(), ["a", "b"]);
}

#[test]
fn a_store_that_does_not_answer_is_asked_once_and_every_name_after_it_is_unknown() {
    let asked = RefCell::new(Vec::new());

    let view = view_of(&names(&["a", "b", "c"]), |name| {
        asked.borrow_mut().push(name.to_owned());
        if name == "a" {
            Presence::Stored
        } else {
            Presence::Unknown
        }
    });

    assert_eq!(view.keyring, KeyringState::Unavailable);
    assert_eq!(
        view.entries
            .iter()
            .map(|entry| entry.stored)
            .collect::<Vec<_>>(),
        [Some(true), None, None],
        "what was answered stays, the rest is unknown and not a no"
    );
    assert_eq!(
        *asked.borrow(),
        ["a", "b"],
        "a locked keyring costs one deadline, not one per name"
    );
}

#[cfg(unix)]
mod keyring {
    use super::*;
    use crate::credentials::use_secret_tool;
    use crate::desktop::credentials::{CredentialsView, view};
    use crate::testkit::TempDir;
    use crate::testkit::backend::write_fake_server;
    use crate::testkit::credentials::FakeSecretTool;

    const CANARY: &str = "canary-secret-value-7f3a9c";

    #[test]
    fn presence_is_asked_of_the_store_by_name_and_no_value_comes_back() {
        let temp = TempDir::new("credentials-view");
        let keyring = FakeSecretTool::install(&temp, &[("hub", CANARY)]);

        let answer: CredentialsView = view(&names(&["hub", "other"]));

        assert_eq!(answer.keyring, KeyringState::Available);
        assert_eq!(
            answer
                .entries
                .iter()
                .map(|entry| (entry.name.as_str(), entry.stored))
                .collect::<Vec<_>>(),
            [("hub", Some(true)), ("other", Some(false))]
        );
        assert_eq!(keyring.asked_for(), ["hub", "other"]);
        for form in [
            format!("{answer:?}"),
            serde_json::to_string(&answer).unwrap(),
        ] {
            assert!(
                !form.contains(CANARY),
                "the value is in no form of the view: {form}"
            );
        }
    }

    #[test]
    fn a_keyring_that_fails_is_unavailable_and_asked_once() {
        let temp = TempDir::new("credentials-view-locked");
        let program = temp.join("locked/secret-tool");
        let asked = temp.join("locked/asked");
        write_fake_server(
            &program,
            &format!(
                "#!/bin/sh\necho \"$5\" >> '{}'\necho 'Cannot autolaunch D-Bus' >&2\nexit 1\n",
                asked.display()
            ),
        );
        let _installed = use_secret_tool(&program);

        let answer = view(&names(&["a", "b"]));

        assert_eq!(answer.keyring, KeyringState::Unavailable);
        assert!(
            answer.entries.iter().all(|entry| entry.stored.is_none()),
            "{answer:?}"
        );
        assert_eq!(std::fs::read_to_string(&asked).unwrap().lines().count(), 1);
    }
}
