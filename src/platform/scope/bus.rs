//! The D-Bus half of a scope: one `StartTransientUnit` call, made on the private socket of the
//! systemd user manager (`$XDG_RUNTIME_DIR/systemd/private`) the way `systemctl --user` reaches
//! it. That socket is a direct connection to the manager, so there is no session bus to start or
//! to find, and it exists exactly when a user manager runs. Linux with the `systemd-scope`
//! feature only.
//!
//! Start at [`start_within`]. The call goes on a thread of its own and the caller waits for it for
//! a limit, because a user manager that is stalled by the very memory pressure the scope is for
//! must not stall the start of a model.
//!
//! The conversation is written out here and not left to a D-Bus connection. The manager stamps
//! every reply on this socket with the sender `org.freedesktop.systemd1`, a well-known name where
//! the specification wants a unique one, and zbus panics on such a header in its executor and never
//! delivers the reply (found against a real manager: the scope was made, the process moved, and the
//! call timed out). So: the SASL `EXTERNAL` handshake, one method call encoded by zbus (its
//! marshalling is the part worth reusing), and a reader of the reply that takes the header fields
//! it needs (the kind, the serial it answers, the error name) and no others.

use super::{ScopeError, TransientScope, Unavailable};
use std::io::{self, Read, Write};
use std::num::NonZeroU32;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use zbus::message::Message;
use zbus::zvariant::Value;

const MANAGER_NAME: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER_INTERFACE: &str = "org.freedesktop.systemd1.Manager";
const METHOD: &str = "StartTransientUnit";
/// What `StartTransientUnit` does when the unit exists already: fail, never replace it.
const MODE: &str = "fail";
/// A scope that failed is collected with the rest, not kept for a `reset-failed` nobody types.
const COLLECT_MODE: &str = "inactive-or-failed";
/// A kernel OOM kill of one process of the scope does not stop the scope. A scope stops on it by
/// default (`DefaultOOMPolicy=stop` in a user manager), which would end the daemon with a probe
/// backend it killed, or a sibling with a backend. systemd knows the property from version 253.
const OOM_POLICY: &str = "continue";
/// The properties a manager that does not know them may be asked without: the call is repeated
/// once without these. Their names are what [`start_within`] reports as dropped.
const OPTIONAL: [&str; 1] = ["OOMPolicy"];
/// The serial of the call with every property, and of the one without the optional ones; a reply
/// names the serial it answers.
const SERIAL_FULL: NonZeroU32 = NonZeroU32::MIN;
const SERIAL_REDUCED: NonZeroU32 = NonZeroU32::MIN.saturating_add(1);
/// The largest message read: a reply to this call is a few dozen bytes.
const MAX_MESSAGE: usize = 1 << 20;
/// The most bytes read while waiting for the reply, signals the manager sends meanwhile included.
const MAX_TRAFFIC: usize = 4 << 20;
/// The error names under which a manager says that it does not know, or will not set, a property
/// (`PropertyReadOnly` is what systemd answers for an unknown one).
const REFUSED_PROPERTY: [&str; 2] = [
    "org.freedesktop.DBus.Error.PropertyReadOnly",
    "org.freedesktop.DBus.Error.InvalidArgs",
];

/// The properties of the scope, in the order the manager is told them: what it is called in
/// `systemctl status`, the one process it holds, when a failed one is collected, the OOM policy
/// (an optional property), and the memory level above which the kernel throttles it, if the
/// person set one.
pub(super) fn properties(
    scope: &TransientScope,
    optional: bool,
) -> Vec<(&'static str, Value<'static>)> {
    let mut properties = vec![
        ("Description", Value::from(scope.description.clone())),
        ("PIDs", Value::from(vec![scope.pid.get()])),
        ("CollectMode", Value::from(COLLECT_MODE)),
    ];
    if optional {
        properties.push(("OOMPolicy", Value::from(OOM_POLICY)));
    }
    if let Some(bytes) = scope.memory_high_bytes {
        properties.push(("MemoryHigh", Value::from(bytes)));
    }
    properties
}

/// `StartTransientUnit(name, mode, properties, [])` as a message of the given serial.
fn encode_call(
    scope: &TransientScope,
    serial: NonZeroU32,
    optional: bool,
) -> Result<Message, ScopeError> {
    let auxiliary: Vec<(&str, Vec<(&str, Value<'_>)>)> = Vec::new();
    let body = (
        scope.unit.as_str(),
        MODE,
        properties(scope, optional),
        auxiliary,
    );
    Message::method_call(MANAGER_PATH, METHOD)
        .and_then(|builder| builder.interface(MANAGER_INTERFACE))
        .and_then(|builder| builder.destination(MANAGER_NAME))
        .and_then(|builder| builder.serial(serial).build(&body))
        .map_err(ScopeError::Encode)
}

/// Asks the manager at `socket` to start `scope`; waits for the answer for at most `limit`. A
/// manager that does not know an optional property refuses the call; it is made again without
/// those properties, and their names are what is returned.
///
/// The call runs on a thread of its own, and every read and write on it is armed with what is
/// left of `limit` (a manager that trickles bytes does not stretch it), so the thread ends by
/// then; the one thing it cannot bound is a `connect` to a socket whose backlog is full, which
/// stays until the manager takes the connection or goes. The caller waits for the thread no
/// longer than `limit` and a short grace.
///
/// # Errors
///
/// [`Unavailable::NoUserManager`] when nothing listens at `socket`; [`ScopeError::TimedOut`] when
/// the answer takes longer than `limit`; [`ScopeError::Refused`] when the manager answers with an
/// error (a unit of that name, a property it will not set); [`ScopeError::Wire`] when the
/// conversation breaks.
pub(super) fn start_within(
    socket: &Path,
    scope: &TransientScope,
    limit: Duration,
) -> Result<Vec<&'static str>, ScopeError> {
    if !socket.exists() {
        return Err(no_manager(socket));
    }
    let (sender, receiver) = mpsc::channel();
    let (socket_owned, scope_owned): (PathBuf, TransientScope) =
        (socket.to_path_buf(), scope.clone());
    std::thread::Builder::new()
        .name("scope-call".into())
        .spawn(move || {
            // best effort: the caller stopped waiting when its limit passed, and nobody is left to tell
            let _ = sender.send(call(&socket_owned, &scope_owned, limit));
        })
        .map_err(ScopeError::Thread)?;
    receiver
        .recv_timeout(limit + GRACE)
        .unwrap_or(Err(ScopeError::TimedOut { limit }))
}

/// How long the caller waits beyond the deadline of the thread, so that the thread's own
/// timeout is the one that reports.
const GRACE: Duration = Duration::from_millis(500);

fn no_manager(socket: &Path) -> ScopeError {
    Unavailable::NoUserManager {
        socket: socket.to_path_buf(),
    }
    .into()
}

/// What the conversation came to.
enum Outcome {
    /// The scope was started; these optional properties were left out.
    Started(Vec<&'static str>),
    Refused {
        name: String,
        message: String,
    },
}

/// The call itself: connect, authenticate, send, and read until the reply arrives.
fn call(
    socket: &Path,
    scope: &TransientScope,
    limit: Duration,
) -> Result<Vec<&'static str>, ScopeError> {
    let full = encode_call(scope, SERIAL_FULL, true)?;
    let reduced = encode_call(scope, SERIAL_REDUCED, false)?;
    let mut link = connect(socket, limit)?;
    match conversation(&mut link, &full, &reduced) {
        Ok(Outcome::Started(dropped)) => Ok(dropped),
        Ok(Outcome::Refused { name, message }) => Err(ScopeError::Refused { name, message }),
        Err(error) => Err(wire_failure(error, limit)),
    }
}

/// The handshake, the call with every property and, if the manager will not set one of them, the
/// call without the optional ones.
fn conversation(link: &mut Link, full: &Message, reduced: &Message) -> io::Result<Outcome> {
    link.authenticate()?;
    link.send(full.data().bytes())?;
    match read_reply(link, SERIAL_FULL)? {
        Reply::Returned => Ok(Outcome::Started(Vec::new())),
        Reply::Failed { name, .. } if REFUSED_PROPERTY.contains(&name.as_str()) => {
            retry_without_optional(link, reduced)
        }
        Reply::Failed { name, message } => Ok(Outcome::Refused { name, message }),
    }
}

fn retry_without_optional(link: &mut Link, reduced: &Message) -> io::Result<Outcome> {
    link.send(reduced.data().bytes())?;
    Ok(match read_reply(link, SERIAL_REDUCED)? {
        Reply::Returned => Outcome::Started(OPTIONAL.to_vec()),
        Reply::Failed { name, message } => Outcome::Refused { name, message },
    })
}

/// The connection and the time that is left to it.
pub(super) struct Link {
    pub(super) stream: UnixStream,
    pub(super) deadline: Instant,
}

/// A socket that is there but does not accept is a manager that has just gone: absent, not broken.
fn connect(socket: &Path, limit: Duration) -> Result<Link, ScopeError> {
    let deadline = Instant::now() + limit;
    let stream = UnixStream::connect(socket).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => no_manager(socket),
        _ => ScopeError::Wire(error),
    })?;
    Ok(Link { stream, deadline })
}

fn wire_failure(error: io::Error, limit: Duration) -> ScopeError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ScopeError::TimedOut { limit },
        _ => ScopeError::Wire(error),
    }
}

impl Link {
    /// Sets the timeouts of the next read or write to what is left of the deadline; `TimedOut`
    /// when nothing is.
    fn arm(&self) -> io::Result<()> {
        let left = self
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))?;
        self.stream.set_read_timeout(Some(left))?;
        self.stream.set_write_timeout(Some(left))
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.arm()?;
        self.stream.write_all(bytes)
    }

    /// Fills `buffer`. Every read is armed anew, so a manager that sends a byte now and then
    /// runs out of the deadline like one that sends nothing.
    pub(super) fn fill(&mut self, buffer: &mut [u8]) -> io::Result<()> {
        let mut done = 0;
        while done < buffer.len() {
            self.arm()?;
            match self.stream.read(&mut buffer[done..]) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(count) => done += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// The SASL handshake of a direct connection: `EXTERNAL` with the user id, in the hex the
    /// protocol asks for, then `BEGIN`. The server knows the user from the socket's credentials.
    fn authenticate(&mut self) -> io::Result<()> {
        let uid = crate::platform::fs::effective_uid().to_string();
        let hex: String = uid.bytes().map(|byte| format!("{byte:02x}")).collect();
        self.send(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
        let answer = self.read_line()?;
        if !answer.starts_with("OK ") {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("the manager did not accept the connection: {answer}"),
            ));
        }
        self.send(b"BEGIN\r\n")
    }

    /// One line of the handshake, without its line break; at most 256 bytes.
    fn read_line(&mut self) -> io::Result<String> {
        let mut line = Vec::new();
        let mut byte = [0_u8];
        while line.len() < 256 {
            self.fill(&mut byte)?;
            if byte[0] == b'\n' {
                return Ok(String::from_utf8_lossy(&line).trim_end().to_owned());
            }
            line.push(byte[0]);
        }
        Err(invalid("a handshake line that does not end"))
    }
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// What the manager answered.
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Returned,
    Failed { name: String, message: String },
}

const METHOD_RETURN: u8 = 2;
const ERROR: u8 = 3;

/// Reads messages until the one that answers `serial`, within the deadline of the link and a
/// byte budget for what the manager sends meanwhile.
fn read_reply(link: &mut Link, serial: NonZeroU32) -> io::Result<Reply> {
    let mut budget = MAX_TRAFFIC;
    loop {
        let message = read_message(link, &mut budget)?;
        let fields = Fields::of(&message)?;
        if fields.reply_serial != Some(serial.get()) {
            continue;
        }
        match message.kind {
            METHOD_RETURN => return Ok(Reply::Returned),
            ERROR => {
                return Ok(Reply::Failed {
                    name: fields.error_name.clone().unwrap_or_default(),
                    message: message.error_text(&fields).unwrap_or_default(),
                });
            }
            _ => {}
        }
    }
}

/// One message as it came: the kind, the header fields and the body, raw.
struct Incoming {
    kind: u8,
    little: bool,
    fields: Vec<u8>,
    body: Vec<u8>,
}

fn read_message(link: &mut Link, budget: &mut usize) -> io::Result<Incoming> {
    let mut fixed = [0_u8; 16];
    link.fill(&mut fixed)?;
    let little = match fixed[0] {
        b'l' => true,
        b'B' => false,
        _ => return Err(invalid("a message that starts with neither l nor B")),
    };
    if fixed[3] != 1 {
        return Err(invalid("a message of a protocol version other than 1"));
    }
    let number = |at: usize| {
        let bytes = [fixed[at], fixed[at + 1], fixed[at + 2], fixed[at + 3]];
        let value = if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        };
        usize::try_from(value).unwrap_or(usize::MAX)
    };
    let (body_length, fields_length) = (number(4), number(12));
    // the header ends at a multiple of eight, the body follows
    let header_padding = (16 + fields_length).next_multiple_of(8) - (16 + fields_length);
    let size = body_length.saturating_add(fields_length);
    if size > MAX_MESSAGE {
        return Err(invalid("a message larger than a reply can be"));
    }
    *budget = budget
        .checked_sub(16 + header_padding + size)
        .ok_or_else(|| invalid("more traffic than a reply is worth"))?;
    let mut fields = vec![0_u8; fields_length];
    link.fill(&mut fields)?;
    link.fill(&mut vec![0_u8; header_padding])?;
    let mut body = vec![0_u8; body_length];
    link.fill(&mut body)?;
    Ok(Incoming {
        kind: fixed[1],
        little,
        fields,
        body,
    })
}

impl Incoming {
    /// The text of an error: the first string of the body, when the header says the body is one.
    fn error_text(&self, fields: &Fields) -> Option<String> {
        (fields.signature.as_deref() == Some("s"))
            .then(|| Cursor::new(&self.body, self.little).string())
            .flatten()
    }
}

/// The header fields this call looks at.
#[derive(Debug, Default)]
struct Fields {
    reply_serial: Option<u32>,
    error_name: Option<String>,
    signature: Option<String>,
}

const FIELD_ERROR_NAME: u8 = 4;
const FIELD_REPLY_SERIAL: u8 = 5;
const FIELD_SIGNATURE: u8 = 8;

impl Fields {
    /// Reads the array of header fields. The protocol has strings, object paths, numbers and
    /// signatures in a header and nothing else: a field of another type, or one cut short, is a
    /// broken message and not a field to skip, so that a field after it is never lost.
    fn of(message: &Incoming) -> io::Result<Self> {
        let mut found = Self::default();
        let mut cursor = Cursor::new(&message.fields, message.little);
        while cursor.align(8).is_some() {
            let broken = || invalid("a header field that is cut short or of an unknown type");
            let code = cursor.byte().ok_or_else(broken)?;
            let signature = cursor.signature().ok_or_else(broken)?;
            let read = match (code, signature.as_str()) {
                (FIELD_REPLY_SERIAL, "u") => cursor.number().map(|n| found.reply_serial = Some(n)),
                (FIELD_ERROR_NAME, "s") => cursor.string().map(|s| found.error_name = Some(s)),
                (FIELD_SIGNATURE, "g") => cursor.signature().map(|s| found.signature = Some(s)),
                // the other fields a message carries are skipped by their type
                (_, "s" | "o") => cursor.string().map(drop),
                (_, "u") => cursor.number().map(drop),
                (_, "g") => cursor.signature().map(drop),
                _ => None,
            };
            read.ok_or_else(broken)?;
        }
        Ok(found)
    }
}

/// A reader of D-Bus marshalled values: strings, numbers and signatures, with their alignment.
struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
    little: bool,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8], little: bool) -> Self {
        Self {
            data,
            at: 0,
            little,
        }
    }

    /// Moves to the next multiple of `boundary`; `None` when that is past the end.
    fn align(&mut self, boundary: usize) -> Option<()> {
        self.at = self.at.checked_next_multiple_of(boundary)?;
        (self.at < self.data.len()).then_some(())
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let slice = self.data.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn number(&mut self) -> Option<u32> {
        self.at = self.at.checked_next_multiple_of(4)?;
        let bytes: [u8; 4] = self.take(4)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    }

    /// A string or an object path: a length, the bytes, a NUL.
    fn string(&mut self) -> Option<String> {
        let length = usize::try_from(self.number()?).ok()?;
        let text = String::from_utf8_lossy(self.take(length)?).into_owned();
        (self.byte()? == 0).then_some(text)
    }

    /// A signature: a one-byte length, the bytes, a NUL.
    fn signature(&mut self) -> Option<String> {
        let length = usize::from(self.byte()?);
        let text = String::from_utf8_lossy(self.take(length)?).into_owned();
        (self.byte()? == 0).then_some(text)
    }
}
