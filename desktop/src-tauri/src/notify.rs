//! The notification of the desktop, with the name of this program on it.
//!
//! A notification server shows a sender by the application name of the call, and may look up the
//! sender's desktop entry too: by the `desktop-entry` hint when there is one, otherwise by searching
//! the installed entries for the application name. The notification plugin sends the file name of
//! the running executable (`inference-brain`) as that name and no hint at all, so a server
//! that searches can land on another installed program, an older build of this one for instance,
//! and print its name. On Linux this module therefore makes the `Notify` call itself, with
//! [`APP_NAME`] as the name and the shell's own application identifier (`tauri.conf.json`, also the
//! Wayland app id because of `enableGTKAppId`) as the desktop entry, so nothing is left to search
//! for. The other systems name the sender from the application bundle (macOS) or its user model id
//! (Windows), stay with the plugin, and have no such module (it is declared for Linux only).
//!
//! The desktop entry named by the hint resolves only once an entry with that identifier is
//! installed (`docs/operation.md`); until then a server falls back to the application name.
//!
//! The connection to the session bus is made on the first notification and kept for the life of the
//! process: a server such as GNOME's closes a notification when the connection that sent it goes
//! away. It is built with a method timeout ([`CALL_TIMEOUT`]), because neither the bus daemon nor
//! the library gives a call one: a server that is connected and never answers would hold the
//! thread of its call for ever. Each call runs on a thread of its own, so such a server holds up
//! nobody but that thread, and only until the timeout.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::zvariant::Value;

/// The name a notification shows as its sender.
pub(crate) const APP_NAME: &str = "Inference Brain";
/// The icon name of the program, as `scripts/install-app.sh` installs it in the icon theme.
pub(crate) const APP_ICON: &str = "inference-brain";
/// How long a call waits for the service to answer: libdbus's own default for a method call.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(25);
/// The hint that names the sender's desktop entry (Desktop Notifications Specification).
const DESKTOP_ENTRY: &str = "desktop-entry";
/// The destination and interface of the notification service.
const SERVICE: &str = "org.freedesktop.Notifications";
/// Its object path.
const OBJECT: &str = "/org/freedesktop/Notifications";

/// Why a notification was not sent.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NotifyError {
    /// The session bus, or the notification service on it, did not take the call.
    #[error("the notification service did not take the call: {0}")]
    Bus(#[from] zbus::Error),
}

/// One notification as the call carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Call {
    /// The title line.
    pub summary: String,
    /// The text under it.
    pub body: String,
    /// The desktop entry of this program, without `.desktop`.
    pub desktop_entry: String,
}

impl Call {
    /// A call for `summary` and `body`, from the program whose application identifier is `identifier`.
    pub(crate) fn new(summary: &str, body: &str, identifier: &str) -> Self {
        Self {
            summary: summary.to_owned(),
            body: body.to_owned(),
            desktop_entry: identifier.to_owned(),
        }
    }

    /// The hints of the call: the sender's desktop entry, and nothing else.
    pub(crate) fn hints(&self) -> HashMap<&'static str, Value<'_>> {
        HashMap::from([(DESKTOP_ENTRY, Value::from(self.desktop_entry.as_str()))])
    }
}

/// The session bus, connected once.
static BUS: OnceLock<Connection> = OnceLock::new();

/// The kept connection to the session bus; made on first use. A thread that loses the race keeps the
/// winner's connection, and its own is dropped before it has sent anything on it.
fn bus() -> Result<&'static Connection, NotifyError> {
    if let Some(connection) = BUS.get() {
        return Ok(connection);
    }
    let made = connect(CALL_TIMEOUT)?;
    Ok(BUS.get_or_init(|| made))
}

/// A connection to the session bus whose calls wait `timeout` for an answer and then fail with
/// `ErrorKind::TimedOut`.
pub(crate) fn connect(timeout: Duration) -> Result<Connection, NotifyError> {
    Ok(Builder::session()?.method_timeout(timeout).build()?)
}

/// Sends `call` on `connection`; the reply is the id the service gave it, which nobody needs.
pub(crate) fn send(connection: &Connection, call: &Call) -> Result<(), NotifyError> {
    let no_actions: Vec<&str> = Vec::new();
    connection.call_method(
        Some(SERVICE),
        OBJECT,
        Some(SERVICE),
        "Notify",
        &(
            APP_NAME,
            0u32,
            APP_ICON,
            call.summary.as_str(),
            call.body.as_str(),
            no_actions,
            call.hints(),
            -1i32,
        ),
    )?;
    Ok(())
}

/// Shows a notification from this program. The call runs on a thread of its own; a failure is said
/// once on standard error with the words of the notification, so a launcher's log keeps them.
pub(crate) fn show(summary: &str, body: &str, identifier: &str) {
    let call = Call::new(summary, body, identifier);
    // The thread ends when the call returns: the service answers, or `CALL_TIMEOUT` passes.
    let started = std::thread::Builder::new()
        .name("notification".to_owned())
        .spawn(move || {
            if let Err(error) = bus().and_then(|connection| send(connection, &call)) {
                say!("inference-brain: {}: {} ({error})", call.summary, call.body);
            }
        });
    if let Err(error) = started {
        say!("inference-brain: {summary}: {body} (no thread for it: {error})");
    }
}
