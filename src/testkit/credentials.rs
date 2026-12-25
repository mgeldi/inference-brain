//! A fake `secret-tool` for tests of anything that resolves `@credential:` values. It answers
//! from a table the test gives and records which credential was asked for, so the real keyring is
//! never reached and `PATH` is never changed for the tests running beside it.

#[cfg(unix)]
use super::TempDir;
#[cfg(unix)]
use super::backend::write_fake_server;
use crate::credentials::{CredentialError, CredentialSource, Keyring};
#[cfg(unix)]
use crate::credentials::{SecretToolGuard, use_secret_tool};
#[cfg(unix)]
use crate::launch::quote::shell_quote;
use crate::sync::LockExt;
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The fake program, installed for the thread that built it until it drops.
#[cfg(unix)]
pub(crate) struct FakeSecretTool {
    asked: PathBuf,
    _installed: SecretToolGuard,
}

#[cfg(unix)]
impl FakeSecretTool {
    /// Installs a `secret-tool` that answers a lookup of each `(name, value)` with the value and
    /// fails every other lookup, as the real one does for a credential nobody stored.
    pub(crate) fn install(temp: &TempDir, secrets: &[(&str, &str)]) -> Self {
        let program = temp.join("fake-secret-tool/secret-tool");
        let asked = temp.join("fake-secret-tool/asked");
        let answers: String = secrets
            .iter()
            .map(|(name, value)| {
                format!(
                    "  {}) printf '%s' {} ;;\n",
                    shell_quote(name, &[]),
                    shell_quote(value, &[])
                )
            })
            .collect();
        write_fake_server(
            &program,
            &format!(
                "#!/bin/sh\n[ \"$1\" = lookup ] || exit 2\necho \"$5\" >> {asked}\ncase \"$5\" in\n{answers}  *) exit 1 ;;\nesac\n",
                asked = shell_quote(&asked.display().to_string(), &[])
            ),
        );
        Self {
            asked,
            _installed: use_secret_tool(&program),
        }
    }

    /// The names looked up so far, in order.
    pub(crate) fn asked_for(&self) -> Vec<String> {
        fs::read_to_string(&self.asked)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// What a [`StandInSource`] does when it is asked for a credential, before it answers.
type OnRead = Box<dyn Fn(&str) + Send + Sync>;

/// A credential source a test hands to a `Supervisor` (`Supervisor::use_keyring`): unlike the fake
/// `secret-tool`, which only the thread that installed it reaches, it answers on the lifecycle
/// worker's thread as well. It answers from a table, records which credential was asked for, and
/// can run a hook on each read (to look at the world at that moment). It can also forget a
/// credential or rotate its value, so a test can show the store changing under a model that is
/// already running. A credential nobody stored is missing, as for the real keyring.
// why: the tests that watch, forget and rotate a credential launch bash fake backends
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) struct StandInSource {
    secrets: Mutex<Vec<(String, String)>>,
    asked: Mutex<Vec<String>>,
    on_read: Option<OnRead>,
}

// why: as above
#[cfg_attr(not(unix), allow(dead_code))]
impl StandInSource {
    /// A source that has stored each `(name, value)`.
    pub(crate) fn storing(secrets: &[(&str, &str)]) -> Arc<Self> {
        Self::with_hook(secrets, None)
    }

    /// [`Self::storing`], running `on_read` with the name before each read is answered.
    pub(crate) fn storing_and_watching(
        secrets: &[(&str, &str)],
        on_read: impl Fn(&str) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::with_hook(secrets, Some(Box::new(on_read)))
    }

    fn with_hook(secrets: &[(&str, &str)], on_read: Option<OnRead>) -> Arc<Self> {
        Arc::new(Self {
            secrets: Mutex::new(
                secrets
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect(),
            ),
            asked: Mutex::new(Vec::new()),
            on_read,
        })
    }

    /// The keyring a `Supervisor` reads from this source.
    pub(crate) fn keyring(self: &Arc<Self>) -> Keyring {
        Keyring::standing_in(Arc::clone(self) as Arc<dyn CredentialSource + Send>)
    }

    /// Forgets the credential `name`, as if it had been removed from the store.
    pub(crate) fn forget(&self, name: &str) {
        self.secrets
            .lock_recover()
            .retain(|(stored, _)| stored != name);
    }

    /// The names asked for so far, in order.
    pub(crate) fn asked_for(&self) -> Vec<String> {
        self.asked.lock_recover().clone()
    }

    /// Stores `value` for `name`, replacing what the store held: the rotation of a credential,
    /// which makes every value an earlier read resolved the old one.
    pub(crate) fn rotate(&self, name: &str, value: &str) {
        let mut secrets = self.secrets.lock_recover();
        match secrets.iter_mut().find(|(stored, _)| stored == name) {
            Some((_, stored)) => *stored = value.to_owned(),
            None => secrets.push((name.to_owned(), value.to_owned())),
        }
    }
}

impl CredentialSource for StandInSource {
    fn read(&self, name: &str) -> Result<String, CredentialError> {
        if let Some(on_read) = &self.on_read {
            on_read(name);
        }
        self.asked.lock_recover().push(name.to_owned());
        self.secrets
            .lock_recover()
            .iter()
            .find(|(stored, _)| stored == name)
            .map(|(_, value)| value.clone())
            .ok_or_else(|| CredentialError::Missing {
                name: name.to_owned(),
            })
    }
}
