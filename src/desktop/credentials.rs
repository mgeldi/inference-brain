//! Which credentials the product uses, and whether the operating-system store holds them: the read
//! behind the Credentials section of Settings (T-09H).
//!
//! The names are the ones the product knows: the optional Hugging Face token, and every
//! `@credential:name` a model of the catalog refers to in its `env`. The gateway token is not one
//! of them, because it has its own door ([`super::token`]). A name is asked of the store as
//! presence only ([`crate::credentials::presence`]): the answer is a word, never a value, and
//! nothing here holds, prints or logs one. A name that nothing in the catalog refers to is not
//! listed, because neither store lists its items without handing out their values.
//!
//! The store may be locked or out of reach (a Secret Service keyring that waits for its owner, no
//! `secret-tool`). The first name it cannot answer for ends the asking, so a locked keyring costs
//! one deadline and not one per name, and the view says [`KeyringState::Unavailable`] with every
//! name it did not get an answer for as unknown.

use crate::credentials::{Presence, presence};
use crate::inference_gateway::TOKEN_CREDENTIAL as GATEWAY_TOKEN;
use crate::product::{HUGGING_FACE_CREDENTIAL, ModelSummary};
use serde::Serialize;
use std::collections::BTreeSet;

/// Whether the store answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyringState {
    /// The store answered for every name asked.
    Available,
    /// The store did not answer for at least one name: it is locked, unreachable or out of time.
    Unavailable,
}

/// One credential the product uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CredentialEntry {
    /// The name in the store.
    pub name: String,
    /// Whether the store holds a value under it; `None` when the store could not say.
    pub stored: Option<bool>,
}

/// The credentials the product uses and what the store says of each, by name, never by value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CredentialsView {
    /// Whether the store answered.
    pub keyring: KeyringState,
    /// The names, sorted.
    pub entries: Vec<CredentialEntry>,
}

/// The credential names a catalog's models refer to as `@credential:name` in their `env`, and the
/// Hugging Face token's. The gateway token's name is never one.
pub(crate) fn known_names(models: &[ModelSummary]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    names.insert(HUGGING_FACE_CREDENTIAL.to_owned());
    for model in models {
        let Some(env) = model.fields.get("env").and_then(|env| env.as_array()) else {
            continue;
        };
        for entry in env.iter().filter_map(|entry| entry.as_str()) {
            names.extend(references_in(entry));
        }
    }
    names.retain(|name| !name.eq_ignore_ascii_case(GATEWAY_TOKEN));
    names
}

/// The names in the `@credential:name` markers of `value`. A name is `A-Za-z0-9._-`, 1 to 128
/// bytes, as `ident::validate` accepts it.
fn references_in(value: &str) -> impl Iterator<Item = String> + '_ {
    const MARKER: &str = "@credential:";
    value.match_indices(MARKER).filter_map(move |(at, _)| {
        let rest = &value[at + MARKER.len()..];
        let end = rest
            .find(|letter: char| {
                !(letter.is_ascii_alphanumeric() || matches!(letter, '.' | '_' | '-'))
            })
            .unwrap_or(rest.len());
        let name = &rest[..end];
        (!name.is_empty() && name.len() <= 128 && !name.bytes().all(|byte| byte == b'.'))
            .then(|| name.to_owned())
    })
}

/// What the store says of each of `names`, asked through `ask`.
pub(crate) fn view_of(names: &BTreeSet<String>, ask: impl Fn(&str) -> Presence) -> CredentialsView {
    let mut keyring = KeyringState::Available;
    let entries = names
        .iter()
        .map(|name| {
            let stored = match keyring {
                KeyringState::Unavailable => None,
                KeyringState::Available => match ask(name) {
                    Presence::Stored => Some(true),
                    Presence::NotStored => Some(false),
                    Presence::Unknown => {
                        keyring = KeyringState::Unavailable;
                        None
                    }
                },
            };
            CredentialEntry {
                name: name.clone(),
                stored,
            }
        })
        .collect();
    CredentialsView { keyring, entries }
}

/// [`view_of`] against the operating-system store.
pub(crate) fn view(names: &BTreeSet<String>) -> CredentialsView {
    view_of(names, presence)
}
