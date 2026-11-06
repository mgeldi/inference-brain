//! Credentials live in the current user's operating-system credential store.
//! Catalog values may refer to them with `@credential:NAME`.
//!
//! A launch's credentials are read once, through a [`CredentialSource`], into a [`SecretEnv`]
//! (`LaunchPlan::materialize`), and `process_lifecycle::backend_process` puts them into the
//! backend's environment: that is the only place a resolved secret lives. A [`SecretEnv`] has no
//! `Display`, its `Debug` prints names, and a plan, an event, an identity and an error never hold
//! one. On Linux the system store is read through `secret-tool`, and every call to it has a
//! deadline: a locked keyring waits for its owner, and a start must not wait with it.
//!
//! The store is the person's own, so a test process never reaches it: with no fake installed
//! (`use_secret_tool`, only for the thread that installed it) the call is refused at `secret_tool`
//! (`platform::paths::refuse_in_test_process`) before anything is spawned.

use crate::ident::{self, IdentError, IdentKind};
#[cfg(unix)]
use crate::platform::paths::refuse_in_test_process;
#[cfg(unix)]
use crate::platform::process::spawn_owned;
#[cfg(windows)]
use crate::platform::windows::credentials::{self as credential_manager, WriteError};
#[cfg(all(test, unix))]
use std::cell::RefCell;
#[cfg(unix)]
use std::ffi::OsString;
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MARKER: &str = "@credential:";
const MAX_NAME_BYTES: usize = 128;
const NAME_KIND: IdentKind<'static> = IdentKind::Key("credential name");

/// How long the credentials of one start may take in all. A start that reads them under the
/// Supervisor lock (the lifecycle lock) holds it meanwhile, and the Secret Service keyring asks its
/// owner to unlock it with a prompt that waits as long as the owner does. Past this the call fails
/// with a typed error that names the credential and `secret-tool` is killed. Credential Manager
/// answers locally and has no deadline. A worker route reads before the lock with a budget of its
/// own; if the locked switch has to read again (the catalog or the request changed meanwhile) it
/// gets a fresh one, so a switch can wait up to twice this, the second time under the lock and
/// still before anything stops.
const SECRET_TOOL_TIMEOUT: Duration = Duration::from_secs(10);

/// How long storing or removing one credential may take. The desktop GUI starts these for a
/// person and holds no lock, and a locked keyring answers with a modal unlock dialog that waits
/// for a password; the person needs longer than a start can spare, but not forever.
#[cfg(unix)]
const SECRET_TOOL_UNLOCK_TIMEOUT: Duration = Duration::from_secs(120);
#[cfg(unix)]
const _: () = assert!(
    SECRET_TOOL_UNLOCK_TIMEOUT.as_secs() > SECRET_TOOL_TIMEOUT.as_secs(),
    "a person at an unlock prompt needs longer than a start under the lifecycle lock"
);

/// Why a credential could not be stored, read or removed. `name` is the credential's name.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CredentialError {
    #[error(transparent)]
    Name(#[from] IdentError),
    #[error("credential value cannot be empty")]
    EmptyValue,
    #[cfg(unix)]
    #[error(
        "OS credential storage needs `secret-tool` and an unlocked Secret Service keyring: {0}"
    )]
    StoreUnavailable(#[source] std::io::Error),
    /// Handing the value to `secret-tool` failed; the text is the operating system's.
    #[cfg(unix)]
    #[error(transparent)]
    Io(std::io::Error),
    #[cfg(unix)]
    #[error("Secret Service rejected the credential: {stderr}")]
    Rejected { stderr: String },
    #[cfg(unix)]
    #[error("read OS credential `{name}`: {source}")]
    Read {
        name: String,
        #[source]
        source: std::io::Error,
    },
    /// The keyring answered **"no such item"**, and nothing else: on Linux `secret-tool lookup`
    /// exited 1 with an empty stdout *and* an empty stderr; on Windows `CredReadW` failed with
    /// `ERROR_NOT_FOUND`. This is the only answer that says the credential is not stored; every
    /// other failure is [`Self::Unreadable`], because a locked, unreachable, or failing keyring
    /// must never be read as an empty one (R-M3-48: the gateway's token is not regenerated on a
    /// read error). One variant for both stores, because the daemon's first start and the
    /// operator's door ask the **same question** on Windows as on Linux, and a Windows read that
    /// was refused must not answer it (N-1).
    #[cfg_attr(
        unix,
        error("credential `{name}` is missing from the Secret Service keyring")
    )]
    #[cfg_attr(
        windows,
        error("credential `{name}` is missing from Windows Credential Manager")
    )]
    Missing { name: String },
    /// The keyring was **not able to answer**: on Linux `secret-tool lookup` failed in some other
    /// way than the bare exit 1 — another code, a code with text on stderr, a signal, an absent
    /// tool; on Windows `CredReadW` refused for a reason that is not `ERROR_NOT_FOUND` (access
    /// denied, no logon session), a credential that carries no value, and bytes that are no text.
    /// Nothing is known about the item, so it is **not** a first start and not an empty keyring.
    /// `detail` is the store's own text, never a value: the stream that carries a secret is not
    /// read on this path.
    #[cfg_attr(
        unix,
        error(
            "the Secret Service keyring could not be asked for credential `{name}`: {detail}; unlock it and try again"
        )
    )]
    #[cfg_attr(
        windows,
        error(
            "the Windows Credential Manager could not be asked for credential `{name}`: {detail}"
        )
    )]
    Unreadable { name: String, detail: String },
    /// `secret-tool` was killed at its deadline; it never said anything about the value.
    #[cfg(unix)]
    #[error(
        "the Secret Service keyring did not answer for credential `{name}` in time; unlock it and try again"
    )]
    TimedOut { name: String },
    /// The stored bytes are not UTF-8. The source is the position of the first bad byte and the
    /// length of the bad sequence, never the bytes: they are the secret, and a `{:?}` of this
    /// error must not print it. Linux reads the tool's stdout, where the bytes arrive; the
    /// Windows reader answers the same fact as [`Self::Unreadable`], because Credential Manager
    /// hands out no length and position an operator can act on.
    #[cfg(unix)]
    #[error("credential `{name}` is not UTF-8: {source}")]
    NotUtf8 {
        name: String,
        #[source]
        source: std::str::Utf8Error,
    },
    /// A launch was handed to the spawn with a credential that nobody read for it. The callers
    /// read what the command names, so this is a bug that stops a backend from starting with the
    /// marker as the value of its variable.
    #[error("credential `{name}` was not read for this start")]
    NotRead { name: String },
    #[cfg(unix)]
    #[error("credential `{name}` is empty or unavailable")]
    Empty { name: String },
    #[cfg(unix)]
    #[error("remove OS credential `{name}`: {source}")]
    Remove {
        name: String,
        #[source]
        source: std::io::Error,
    },
    /// `secret-tool clear` failed; the text is what it printed.
    #[cfg(unix)]
    #[error("{stderr}")]
    RemoveRejected { stderr: String },
    #[cfg(windows)]
    #[error("Windows Credential Manager limits a credential to 2560 bytes")]
    TooLong,
    #[cfg(windows)]
    #[error("Windows Credential Manager rejected the credential: {0}")]
    WindowsRejected(#[source] std::io::Error),
    #[cfg(windows)]
    #[error("remove Windows credential: {0}")]
    WindowsRemove(#[source] std::io::Error),
}

/// Where the credentials of a launch are read from. The system store implements it
/// ([`SystemKeyring`]); a test stands a fake in ([`Keyring::standing_in`]), because the
/// thread-local fake `secret-tool` of [`use_secret_tool`] does not reach the lifecycle worker's
/// thread.
pub(crate) trait CredentialSource: Sync {
    /// The secret stored under `name`. The error names the credential, never a value.
    fn read(&self, name: &str) -> Result<String, CredentialError>;
}

impl<T: CredentialSource + Send + ?Sized> CredentialSource for Arc<T> {
    fn read(&self, name: &str) -> Result<String, CredentialError> {
        (**self).read(name)
    }
}

/// The operating system's credential store. One value serves the reads of one start: they share
/// the budget of [`SECRET_TOOL_TIMEOUT`] that runs from its creation, so a start with several
/// credentials waits for the keyring once.
pub(crate) struct SystemKeyring {
    started: Instant,
    budget: Duration,
}

impl SystemKeyring {
    pub(crate) fn new() -> Self {
        Self::within(SECRET_TOOL_TIMEOUT)
    }

    fn within(budget: Duration) -> Self {
        Self {
            started: Instant::now(),
            budget,
        }
    }
}

impl CredentialSource for SystemKeyring {
    fn read(&self, name: &str) -> Result<String, CredentialError> {
        get_within(name, self.budget.saturating_sub(self.started.elapsed()))
    }
}

/// What a `Supervisor` reads credentials from: the system store, or in a test a source the test
/// supplies. It is the seam for the reads under the lock and for the worker routes that read
/// before it (the lifecycle worker is another thread than the test's).
#[derive(Clone, Default)]
pub(crate) struct Keyring {
    #[cfg(test)]
    stand_in: Option<Arc<dyn CredentialSource + Send>>,
}

impl Keyring {
    /// The reader for the credentials of one start.
    pub(crate) fn start(&self) -> Box<dyn CredentialSource + '_> {
        #[cfg(test)]
        if let Some(stand_in) = &self.stand_in {
            return Box::new(Arc::clone(stand_in));
        }
        Box::new(SystemKeyring::new())
    }

    /// A keyring that answers from `source`.
    #[cfg(all(test, unix))]
    pub(crate) fn standing_in(source: Arc<dyn CredentialSource + Send>) -> Self {
        Self {
            stand_in: Some(source),
        }
    }
}

impl std::fmt::Debug for Keyring {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Keyring")
    }
}

/// The credential a catalog `env` value names (`@credential:NAME`), if it names one.
pub(crate) fn marker_name(value: &str) -> Option<&str> {
    value.strip_prefix(MARKER)
}

/// The secrets a launch's `@credential:` values stand for, each with the variable it is the value
/// of and the credential it was read from. It is the one place a resolved secret lives: the plan
/// and the command keep the marker, and this is built from the plan right before the spawn
/// (`LaunchPlan::materialize`) and dropped with it, on every early return too.
///
/// It has no `Display`, no `Clone` and no `Debug` of a value: `Debug` prints the variable names.
/// Dropping it overwrites the secrets it holds with zeros, best effort: the compiler is not bound
/// to keep the stores, and the copies it does not own stay as they are (the environment of the
/// `Command` that `set_on` fills, which std owns, and whatever the operating system keeps of the
/// pipe `secret-tool` answered through).
#[derive(Default)]
pub(crate) struct SecretEnv {
    entries: Vec<Secret>,
}

struct Secret {
    variable: String,
    credential: String,
    value: String,
}

impl Drop for Secret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.value).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

impl Secret {
    fn is_for(&self, variable: &str, credential: &str) -> bool {
        self.variable == variable && self.credential == credential
    }
}

impl SecretEnv {
    /// The secrets for the markers of `env`, read from `source` one after the other, in the order
    /// of `env`. A value that is not a marker is never looked up. The first credential that
    /// cannot be read fails the call, and what was read before it is dropped.
    pub(crate) fn resolve(
        env: &[(String, String)],
        source: &dyn CredentialSource,
    ) -> Result<Self, CredentialError> {
        let mut entries = Vec::new();
        for (variable, value) in env {
            if let Some(credential) = marker_name(value) {
                entries.push(Secret {
                    variable: variable.clone(),
                    credential: credential.to_owned(),
                    value: source.read(credential)?,
                });
            }
        }
        Ok(Self { entries })
    }

    /// Whether these are the secrets of exactly the markers `env` holds, variable for variable and
    /// in order: what was read for one command may start another only then.
    pub(crate) fn covers(&self, env: &[(String, String)]) -> bool {
        env.iter()
            .filter_map(|(variable, value)| marker_name(value).map(|name| (variable, name)))
            .eq(self
                .entries
                .iter()
                .map(|secret| (&secret.variable, secret.credential.as_str())))
    }

    /// Sets `env` on `process`, every marker replaced by its secret and any other value as
    /// written: the one place a secret leaves this type, straight into the environment of the
    /// process, with no copy of it made on the way. A marker these secrets were not read for fails
    /// the call; the caller drops the process then.
    pub(crate) fn set_on(
        &self,
        process: &mut Command,
        env: &[(String, String)],
    ) -> Result<(), CredentialError> {
        for pair in self.resolved(env) {
            let (variable, value) = pair?;
            process.env(variable, value);
        }
        Ok(())
    }

    /// Each variable of `env` with its value, a marker's replaced by the secret read for it.
    fn resolved<'a>(
        &'a self,
        env: &'a [(String, String)],
    ) -> impl Iterator<Item = Result<(&'a str, &'a str), CredentialError>> {
        let mut secrets = self.entries.iter();
        env.iter()
            .map(move |(variable, value)| match marker_name(value) {
                None => Ok((variable.as_str(), value.as_str())),
                Some(credential) => match secrets.next() {
                    Some(secret) if secret.is_for(variable, credential) => {
                        Ok((variable.as_str(), secret.value.as_str()))
                    }
                    _ => Err(CredentialError::NotRead {
                        name: credential.to_owned(),
                    }),
                },
            })
    }

    /// [`Self::resolved`] as owned pairs, for the tests that compare them.
    #[cfg(test)]
    fn apply(&self, env: &[(String, String)]) -> Result<Vec<(String, String)>, CredentialError> {
        self.resolved(env)
            .map(|pair| pair.map(|(variable, value)| (variable.to_owned(), value.to_owned())))
            .collect()
    }
}

impl std::fmt::Debug for SecretEnv {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SecretEnv")
            .field(
                "variables",
                &self
                    .entries
                    .iter()
                    .map(|secret| secret.variable.as_str())
                    .collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

/// `env` with every marker replaced, read from the system store within `timeout` in all: what the
/// credential tests compare. A start reads through [`SecretEnv::resolve`].
#[cfg(test)]
fn resolve_env_within(
    env: &[(String, String)],
    timeout: Duration,
) -> Result<Vec<(String, String)>, CredentialError> {
    SecretEnv::resolve(env, &SystemKeyring::within(timeout))?.apply(env)
}

/// [`resolve_env_within`] with the budget of a start.
#[cfg(test)]
fn resolve_env(env: &[(String, String)]) -> Result<Vec<(String, String)>, CredentialError> {
    resolve_env_within(env, SECRET_TOOL_TIMEOUT)
}

/// The secret stored under `name`, read with the budget of a start: what the daemon asks of
/// the keyring for its gateway token. The value reaches the caller's memory and the credential
/// store, nothing else; an error names the credential, never a value.
pub(crate) fn read(name: &str) -> Result<String, CredentialError> {
    get_within(name, SECRET_TOOL_TIMEOUT)
}

/// [`read`] with the patience of a person at a terminal: a locked keyring asks to be unlocked,
/// and `ib gateway token` may wait for the owner.
pub(crate) fn read_for_operator(name: &str) -> Result<String, CredentialError> {
    #[cfg(unix)]
    {
        get_within(name, SECRET_TOOL_UNLOCK_TIMEOUT)
    }
    #[cfg(windows)]
    {
        get_within(name, SECRET_TOOL_TIMEOUT)
    }
}

pub(crate) fn store(name: &str, value: &str) -> Result<(), CredentialError> {
    ident::validate(NAME_KIND, name, MAX_NAME_BYTES)?;
    if value.is_empty() {
        return Err(CredentialError::EmptyValue);
    }
    #[cfg(unix)]
    {
        store_within(name, value, SECRET_TOOL_UNLOCK_TIMEOUT)
    }
    #[cfg(windows)]
    {
        windows_store(name, value)
    }
}

/// `secret-tool store` of `value` under `name`, within `timeout`.
#[cfg(unix)]
fn store_within(name: &str, value: &str, timeout: Duration) -> Result<(), CredentialError> {
    let mut command = Command::new(secret_tool());
    command
        .args([
            "store",
            "--label=Inference Brain credential",
            "service",
            "inference-brain",
            "name",
            name,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let process = spawn_owned(&mut command).map_err(CredentialError::StoreUnavailable)?;
    let output = process
        .output_within(value.as_bytes(), timeout)
        .map_err(|source| {
            CredentialError::of_run(name, source, |_, source| CredentialError::Io(source))
        })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(CredentialError::Rejected {
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

/// The secret stored under `name`, within `timeout`.
#[cfg(unix)]
fn get_within(name: &str, timeout: Duration) -> Result<String, CredentialError> {
    ident::validate(NAME_KIND, name, MAX_NAME_BYTES)?;
    let output = run_secret_tool(
        &["lookup", "service", "inference-brain", "name", name],
        timeout,
    )
    .map_err(|source| {
        CredentialError::of_run(name, source, |name, source| CredentialError::Read {
            name,
            source,
        })
    })?;
    if !output.status.success() {
        return Err(lookup_refusal(name, &output));
    }
    let mut value =
        String::from_utf8(output.stdout).map_err(|source| CredentialError::NotUtf8 {
            name: name.to_owned(),
            source: source.utf8_error(),
        })?;
    if value.ends_with('\n') {
        value.pop();
    }
    if value.is_empty() {
        return Err(CredentialError::Empty {
            name: name.to_owned(),
        });
    }
    Ok(value)
}

/// The secret stored under `name`. Credential Manager answers locally, so `_timeout` is not used.
#[cfg(windows)]
fn get_within(name: &str, _timeout: Duration) -> Result<String, CredentialError> {
    ident::validate(NAME_KIND, name, MAX_NAME_BYTES)?;
    windows_get(name)
}

/// What a failed `secret-tool lookup` says (R-M3-48): **only** the tool's bare exit 1, with
/// nothing on either stream, is "no such item". Anything else — another code, a signal, text on
/// stderr — is a keyring that could not be asked, and the caller must not treat it as an empty
/// one. The detail is the tool's own message and the code it left; stdout is never read here, and
/// it is the stream that carries a secret.
#[cfg(unix)]
fn lookup_refusal(name: &str, output: &std::process::Output) -> CredentialError {
    let silent = output.stdout.is_empty() && output.stderr.is_empty();
    if output.status.code() == Some(1) && silent {
        return CredentialError::Missing {
            name: name.to_owned(),
        };
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let code = match output.status.code() {
        Some(code) => format!("`secret-tool lookup` exited {code}"),
        None => "`secret-tool lookup` ended on a signal".to_owned(),
    };
    let detail = if said.is_empty() {
        code
    } else {
        format!("{code}: {said}")
    };
    CredentialError::Unreadable {
        name: name.to_owned(),
        detail,
    }
}

pub(crate) fn remove(name: &str) -> Result<(), CredentialError> {
    ident::validate(NAME_KIND, name, MAX_NAME_BYTES)?;
    #[cfg(unix)]
    {
        remove_within(name, SECRET_TOOL_UNLOCK_TIMEOUT)
    }
    #[cfg(windows)]
    {
        windows_remove(name)
    }
}

/// `secret-tool clear` of the credential `name`, within `timeout`.
#[cfg(unix)]
fn remove_within(name: &str, timeout: Duration) -> Result<(), CredentialError> {
    let output = run_secret_tool(
        &["clear", "service", "inference-brain", "name", name],
        timeout,
    )
    .map_err(|source| {
        CredentialError::of_run(name, source, |name, source| CredentialError::Remove {
            name,
            source,
        })
    })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(CredentialError::RemoveRejected {
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

/// `secret-tool` with `arguments`, run to its end as an owned child within `timeout`: no input,
/// and everything it prints collected. A run that takes longer is killed and fails with
/// [`std::io::ErrorKind::TimedOut`].
#[cfg(unix)]
fn run_secret_tool(arguments: &[&str], timeout: Duration) -> std::io::Result<std::process::Output> {
    let mut command = Command::new(secret_tool());
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    spawn_owned(&mut command)?.output_within(&[], timeout)
}

#[cfg(unix)]
impl CredentialError {
    /// What a failed `secret-tool` run on credential `name` is: a missed deadline, or else what
    /// `other` makes of the I/O error.
    fn of_run(
        name: &str,
        source: std::io::Error,
        other: impl FnOnce(String, std::io::Error) -> Self,
    ) -> Self {
        if source.kind() == std::io::ErrorKind::TimedOut {
            Self::TimedOut {
                name: name.to_owned(),
            }
        } else {
            other(name.to_owned(), source)
        }
    }
}

/// The `secret-tool` program: the one on `PATH`, or, in a test, the fake the test installed for
/// its thread with [`use_secret_tool`]. A test process that installed none is refused
/// (`refuse_in_test_process`): the real program would read the person's own keyring through the
/// session bus it inherits, and may put its unlock prompt on their screen.
#[cfg(unix)]
fn secret_tool() -> OsString {
    #[cfg(test)]
    if let Some(fake) = FAKE_SECRET_TOOL.with(|fake| fake.borrow().clone()) {
        return fake;
    }
    refuse_in_test_process(
        "keyring (secret-tool)",
        "install a fake with `use_secret_tool` (`testkit::credentials::FakeSecretTool`), or hand the code a `Keyring::standing_in` / `StandInSource`; a fake only reaches the thread that installed it",
    );
    OsString::from("secret-tool")
}

#[cfg(all(test, unix))]
thread_local! {
    static FAKE_SECRET_TOOL: RefCell<Option<OsString>> = const { RefCell::new(None) };
}

/// Runs `program` in place of `secret-tool` for the calls this thread makes until the guard
/// drops, so a test never reaches the real keyring and never changes `PATH` for the threads
/// running beside it.
#[cfg(all(test, unix))]
pub(crate) fn use_secret_tool(program: &std::path::Path) -> SecretToolGuard {
    let outer =
        FAKE_SECRET_TOOL.with(|fake| fake.borrow_mut().replace(program.as_os_str().to_owned()));
    SecretToolGuard { outer }
}

/// Puts back what the thread ran before [`use_secret_tool`]: an outer fake when guards nest,
/// else the real `secret-tool`.
#[cfg(all(test, unix))]
pub(crate) struct SecretToolGuard {
    outer: Option<OsString>,
}

#[cfg(all(test, unix))]
impl Drop for SecretToolGuard {
    fn drop(&mut self) {
        let outer = self.outer.take();
        FAKE_SECRET_TOOL.with(|fake| *fake.borrow_mut() = outer);
    }
}

#[cfg(windows)]
fn windows_store(name: &str, value: &str) -> Result<(), CredentialError> {
    credential_manager::write(name, value.as_bytes()).map_err(|error| match error {
        WriteError::TooLong => CredentialError::TooLong,
        WriteError::Rejected(source) => CredentialError::WindowsRejected(source),
    })
}

#[cfg(windows)]
fn windows_get(name: &str) -> Result<String, CredentialError> {
    read_answer(name, credential_manager::read(name))
}

/// What one answer of a credential store means for one name: the value it gave; its own "no such
/// item" (`Ok(None)`, which on Windows is `CredReadW` failing with `ERROR_NOT_FOUND` and on Linux
/// is `secret-tool lookup`'s bare exit 1 with nothing on either stream), which is the store's
/// `Missing`; and every `Err`, a store that **could not be asked**, which is `Unreadable` on every
/// platform. The two answers are never the same, and a caller that confuses them generates a
/// gateway token over a refusal and overwrites the value the clients hold (R-M3-48, N-1) — so the
/// split is one function, portable, and `a_refused_read_is_no_missing_item_on_either_store` pins it
/// where it runs: the FFI that decides `Ok(None)` from `Err` is the Windows target's to compile.
#[cfg(any(windows, test))]
fn read_answer(
    name: &str,
    answer: Result<Option<String>, std::io::Error>,
) -> Result<String, CredentialError> {
    match answer {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err(CredentialError::Missing {
            name: name.to_owned(),
        }),
        Err(source) => Err(CredentialError::Unreadable {
            name: name.to_owned(),
            detail: source.to_string(),
        }),
    }
}

#[cfg(windows)]
fn windows_remove(name: &str) -> Result<(), CredentialError> {
    credential_manager::delete(name).map_err(CredentialError::WindowsRemove)
}

mod presence;
pub(crate) use presence::{Presence, presence};

#[cfg(all(test, unix))]
mod secret_tool_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_credential_markers_trigger_lookup() {
        let env = |value: &str| vec![("KEY".to_owned(), value.to_owned())];
        assert_eq!(
            resolve_env(&env("ordinary=value")).unwrap(),
            env("ordinary=value")
        );
        assert!(resolve_env(&env("@credential:")).is_err());
        assert!(ident::validate(NAME_KIND, "with space", MAX_NAME_BYTES).is_err());
        assert!(ident::validate(NAME_KIND, "HF_TOKEN", MAX_NAME_BYTES).is_ok());
    }

    /// A source that has stored `(name, value)` pairs.
    struct Table(Vec<(&'static str, &'static str)>);

    impl CredentialSource for Table {
        fn read(&self, name: &str) -> Result<String, CredentialError> {
            self.0
                .iter()
                .find(|(stored, _)| *stored == name)
                .map(|(_, value)| (*value).to_owned())
                .ok_or_else(|| CredentialError::NotRead {
                    name: name.to_owned(),
                })
        }
    }

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn secret_env_debug_prints_names_never_values() {
        let source = Table(vec![("hf-token", "fake-secret-value")]);
        let secrets = SecretEnv::resolve(
            &env(&[
                ("HF_TOKEN", "@credential:hf-token"),
                ("CUDA_DEVICE_ORDER", "PCI_BUS_ID"),
            ]),
            &source,
        )
        .unwrap();

        for text in [format!("{secrets:?}"), format!("{secrets:#?}")] {
            assert!(text.contains("HF_TOKEN"), "{text}");
            assert!(!text.contains("fake-secret-value"), "{text}");
            assert!(
                !text.contains("CUDA_DEVICE_ORDER"),
                "only secrets are held: {text}"
            );
        }
    }

    #[test]
    fn secrets_cover_exactly_the_markers_they_were_read_for() {
        let source = Table(vec![("one", "value-one"), ("two", "value-two")]);
        let command_env = env(&[
            ("A", "@credential:one"),
            ("PLAIN", "kept"),
            ("B", "@credential:two"),
        ]);
        let secrets = SecretEnv::resolve(&command_env, &source).unwrap();

        assert!(secrets.covers(&command_env));
        assert_eq!(
            secrets.apply(&command_env).unwrap(),
            env(&[("A", "value-one"), ("PLAIN", "kept"), ("B", "value-two")])
        );
        // Another credential, another variable, another count or another order is not covered.
        for other in [
            vec![("A", "@credential:two"), ("B", "@credential:two")],
            vec![("X", "@credential:one"), ("B", "@credential:two")],
            vec![("A", "@credential:one")],
            vec![("B", "@credential:two"), ("A", "@credential:one")],
            vec![
                ("A", "@credential:one"),
                ("B", "@credential:two"),
                ("C", "@credential:three"),
            ],
        ] {
            assert!(!secrets.covers(&env(&other)), "{other:?}");
        }
        // A command with no marker is covered by what was read for none.
        assert!(SecretEnv::default().covers(&env(&[("PLAIN", "kept")])));
    }

    #[test]
    fn a_marker_nobody_read_a_secret_for_is_an_error_not_a_literal() {
        let secrets = SecretEnv::default();

        let error = secrets
            .apply(&env(&[("A", "@credential:one")]))
            .unwrap_err();

        assert!(
            matches!(&error, CredentialError::NotRead { name } if name == "one"),
            "{error}"
        );
    }

    #[test]
    fn a_failed_read_names_the_credential_and_keeps_nothing() {
        let source = Table(vec![("one", "value-one")]);

        let error = SecretEnv::resolve(
            &env(&[("A", "@credential:one"), ("B", "@credential:two")]),
            &source,
        )
        .unwrap_err();

        assert!(error.to_string().contains("`two`"), "{error}");
        assert!(!error.to_string().contains("value-one"));
    }

    #[test]
    fn error_text_is_unchanged() {
        let name = || "HF_TOKEN".to_owned();
        let mut cases = vec![
            (
                CredentialError::Name(IdentError::NotKey {
                    label: "credential name".to_owned(),
                }),
                "credential name must use only ASCII letters, digits, '.', '_' or '-'".to_owned(),
            ),
            (
                CredentialError::EmptyValue,
                "credential value cannot be empty".to_owned(),
            ),
            (
                CredentialError::NotRead { name: name() },
                "credential `HF_TOKEN` was not read for this start".to_owned(),
            ),
        ];
        #[cfg(unix)]
        {
            let not_utf8 = String::from_utf8(vec![0xff]).unwrap_err().utf8_error();
            let not_utf8_text = not_utf8.to_string();
            cases.push((
                CredentialError::NotUtf8 {
                    name: name(),
                    source: not_utf8,
                },
                format!("credential `HF_TOKEN` is not UTF-8: {not_utf8_text}"),
            ));
        }
        #[cfg(unix)]
        {
            let io = || std::io::Error::other("denied");
            cases.extend([
                (
                    CredentialError::StoreUnavailable(io()),
                    "OS credential storage needs `secret-tool` and an unlocked Secret Service keyring: denied".to_owned(),
                ),
                (CredentialError::Io(io()), "denied".to_owned()),
                (
                    CredentialError::Rejected {
                        stderr: "locked".to_owned(),
                    },
                    "Secret Service rejected the credential: locked".to_owned(),
                ),
                (
                    CredentialError::Read {
                        name: name(),
                        source: io(),
                    },
                    "read OS credential `HF_TOKEN`: denied".to_owned(),
                ),
                (
                    CredentialError::Missing { name: name() },
                    "credential `HF_TOKEN` is missing from the Secret Service keyring".to_owned(),
                ),
                (
                    CredentialError::Unreadable {
                        name: name(),
                        detail: "`secret-tool lookup` exited 2: The Secret Service is not running"
                            .to_owned(),
                    },
                    "the Secret Service keyring could not be asked for credential `HF_TOKEN`: `secret-tool lookup` exited 2: The Secret Service is not running; unlock it and try again".to_owned(),
                ),
                (
                    CredentialError::Empty { name: name() },
                    "credential `HF_TOKEN` is empty or unavailable".to_owned(),
                ),
                (
                    CredentialError::TimedOut { name: name() },
                    "the Secret Service keyring did not answer for credential `HF_TOKEN` in time; unlock it and try again".to_owned(),
                ),
                (
                    CredentialError::Remove {
                        name: name(),
                        source: io(),
                    },
                    "remove OS credential `HF_TOKEN`: denied".to_owned(),
                ),
                (
                    CredentialError::RemoveRejected {
                        stderr: "no such item".to_owned(),
                    },
                    "no such item".to_owned(),
                ),
            ]);
        }
        #[cfg(windows)]
        {
            let io = || std::io::Error::other("denied");
            cases.extend([
                (
                    CredentialError::TooLong,
                    "Windows Credential Manager limits a credential to 2560 bytes".to_owned(),
                ),
                (
                    CredentialError::WindowsRejected(io()),
                    "Windows Credential Manager rejected the credential: denied".to_owned(),
                ),
                (
                    CredentialError::Missing { name: name() },
                    "credential `HF_TOKEN` is missing from Windows Credential Manager".to_owned(),
                ),
                (
                    CredentialError::Unreadable {
                        name: name(),
                        detail: "Access is denied. (os error 5)".to_owned(),
                    },
                    "the Windows Credential Manager could not be asked for credential `HF_TOKEN`: Access is denied. (os error 5)".to_owned(),
                ),
                (
                    CredentialError::WindowsRemove(io()),
                    "remove Windows credential: denied".to_owned(),
                ),
            ]);
        }
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    /// R-M3-48 with N-1: the store gives **three** answers to a read and only one of them says
    /// the item is not there. `Ok(None)` is the store's own "no such item" — on Windows
    /// `CredReadW` failing with `ERROR_NOT_FOUND`, on Linux `secret-tool lookup`'s bare exit 1
    /// with nothing on either stream — and it is the `Missing` a first start and the operator's
    /// door act on. Every `Err` is a store that **refused**: access denied, no logon session for
    /// a service account, a credential carrying no value, bytes that are no text, a success that
    /// handed back no record. That is `Unreadable`, the same answer the Linux keyring gives for a
    /// store it could not ask, and it is never a first start — a daemon that drew a fresh token
    /// over a refusal overwrites the value its clients were configured with, and an empty value
    /// is a guarded port that answers 401 to everyone with nothing said. The Windows FFI cannot
    /// run here, so the mapping that carries the difference is pinned as the pure function it is,
    /// on every target.
    #[test]
    fn a_refused_read_is_no_missing_item_on_either_store() {
        let key = "gateway-token";
        // The value of a read that succeeded travels through untouched.
        let value = read_answer(key, Ok(Some("a-synthetic-token".to_owned())));
        assert!(
            matches!(value.as_deref(), Ok("a-synthetic-token")),
            "a value the store gave is the value the caller gets: {value:?}"
        );
        // The store's own "there is none", and nothing else, is the miss.
        assert!(matches!(
            read_answer(key, Ok(None)),
            Err(CredentialError::Missing { name }) if name == key
        ));
        // Every refusal is the store's answer about **itself**, in its own words, and names no
        // value: the whole point of the split.
        let refusals = [
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
            std::io::Error::from_raw_os_error(1312),
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the credential carries no value",
            ),
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the credential is not a UTF-8 value",
            ),
            std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "the Credential Manager answered success with no record",
            ),
        ];
        for source in refusals {
            let error = read_answer(key, Err(source)).expect_err("a refused read gives no value");
            assert!(
                matches!(&error, CredentialError::Unreadable { name, detail }
                    if name == key && !detail.is_empty()),
                "a store that refused is `Unreadable`, never a miss: {error}"
            );
            assert!(
                !matches!(error, CredentialError::Missing { .. }),
                "a refusal opens no first start: {error}"
            );
            assert!(
                !error.to_string().contains("a-synthetic-token"),
                "the words of a refusal carry no value: {error}"
            );
        }
    }
}
