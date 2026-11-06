//! The wire half of a scope: `StartTransientUnit` as the systemd user manager receives it, and the
//! manager's replies as it sends them.
//!
//! Two fake managers listen on a unix socket of the test's own, in this process:
//!
//! - One is a zbus peer-to-peer server (`Served`). Its method declares the real signature
//!   (`ssa(sv)a(sa(sv))`), so a call whose arguments have another shape is refused by an
//!   implementation that is not ours, and fails the test.
//! - The other writes its replies byte by byte (`Raw`), stamped with the sender
//!   `org.freedesktop.systemd1` as the real manager stamps them, which zbus cannot read.
//!
//! Nothing here touches a real user manager, a session bus or `XDG_RUNTIME_DIR`; the one test
//! against the real manager is `probe_tests`, ignored.

use super::bus::{Link, properties, start_within};
use super::{ScopeError, ScopeRequest, ScopeRole, TransientScope, Unavailable};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, TempDir};
use crate::units::{Mib, Pid};
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

/// What the fake manager was asked.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    name: String,
    mode: String,
    properties: Vec<(String, OwnedValue)>,
    auxiliary: Vec<(String, Vec<(String, OwnedValue)>)>,
}

/// What the fake manager does with the call.
enum Answer {
    Job,
    Error(&'static str),
    /// Waits for the sender (held by the test) to send or drop before it answers.
    Hang(Mutex<Receiver<()>>),
}

struct FakeManager {
    asked: Arc<Mutex<Vec<Asked>>>,
    answer: Answer,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl FakeManager {
    fn start_transient_unit(
        &self,
        name: String,
        mode: String,
        properties: Vec<(String, OwnedValue)>,
        auxiliary: Vec<(String, Vec<(String, OwnedValue)>)>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        self.asked.lock_recover().push(Asked {
            name,
            mode,
            properties,
            auxiliary,
        });
        let job = |number: u32| {
            OwnedObjectPath::try_from(format!("/org/freedesktop/systemd1/job/{number}"))
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
        };
        match &self.answer {
            Answer::Job => job(1),
            Answer::Error(message) => Err(zbus::fdo::Error::Failed((*message).to_owned())),
            Answer::Hang(release) => {
                // best effort: a closed sender is the release too
                let _ = release.lock_recover().recv();
                job(2)
            }
        }
    }
}

/// A fake manager listening on a socket in a directory whose name is hard for an address to carry
/// (a space, a comma, a percent sign): the escaping is part of what is tested.
struct Served {
    _temp: TempDir,
    socket: PathBuf,
    asked: Arc<Mutex<Vec<Asked>>>,
    stop: Sender<()>,
    server: Option<JoinHandle<()>>,
}

impl Served {
    fn new(answer: Answer) -> Self {
        let temp = TempDir::new("scope-wire");
        let socket = temp.join("odd dir, 100%/private");
        std::fs::create_dir_all(socket.parent().expect("has a parent")).expect("directory");
        let listener = UnixListener::bind(&socket).expect("a listening socket");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let manager = FakeManager {
            asked: Arc::clone(&asked),
            answer,
        };
        let (stop, stopped) = mpsc::channel::<()>();
        // ends when the test sends or drops `stop`, which `Drop` does; joined there
        let server = std::thread::spawn(move || serve_one(&listener, manager, &stopped));
        Self {
            _temp: temp,
            socket,
            asked,
            stop,
            server: Some(server),
        }
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock_recover().clone()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        // best effort: the server thread may have ended already
        let _ = self.stop.send(());
        if let Some(server) = self.server.take() {
            // best effort: a server thread that panicked has told the test already
            let _ = server.join();
        }
    }
}

/// Accepts one connection, serves the manager on it, and holds it until `stopped` fires.
#[allow(deprecated)] // why: the blocking builder takes a std stream only through the deprecated `unix_stream`
fn serve_one(listener: &UnixListener, manager: FakeManager, stopped: &Receiver<()>) {
    let Ok((stream, _)) = listener.accept() else {
        return;
    };
    let connection = zbus::blocking::connection::Builder::unix_stream(stream)
        .p2p()
        .server(zbus::Guid::generate())
        .and_then(|builder| builder.serve_at("/org/freedesktop/systemd1", manager))
        .and_then(|builder| builder.build());
    let Ok(_connection) = connection else {
        return;
    };
    // best effort: a dropped sender is the stop as well
    let _ = stopped.recv();
}

fn scope(memory_high: Option<Mib>) -> TransientScope {
    TransientScope::of(&ScopeRequest {
        role: ScopeRole::Backend,
        label: "synthetic-model",
        pid: Pid::from(31337),
        memory_high,
    })
}

fn property<'a>(asked: &'a Asked, key: &str) -> &'a OwnedValue {
    &asked
        .properties
        .iter()
        .find(|(name, _)| name == key)
        .unwrap_or_else(|| panic!("no property {key} in {:?}", asked.properties))
        .1
}

#[test]
fn the_call_has_the_signature_and_the_arguments_of_start_transient_unit() {
    let served = Served::new(Answer::Job);

    start_within(&served.socket, &scope(None), PATIENCE).expect("the manager accepted");

    let asked = served.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let asked = &asked[0];
    assert_eq!(
        asked.name,
        "inference-brain-backend-synthetic-model-31337.scope"
    );
    assert_eq!(asked.mode, "fail", "an existing unit is never replaced");
    assert!(asked.auxiliary.is_empty());
    let keys: Vec<&str> = asked
        .properties
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        keys,
        ["Description", "PIDs", "CollectMode", "OOMPolicy"],
        "every scope is told what a kernel OOM kill of one of its processes means"
    );
    assert_eq!(
        String::try_from(property(asked, "Description").try_clone().expect("clones"))
            .expect("a string"),
        "Inference Brain backend synthetic-model (pid 31337)"
    );
    assert_eq!(
        Vec::<u32>::try_from(property(asked, "PIDs").try_clone().expect("clones"))
            .expect("an array of u32"),
        [31337],
        "the scope holds exactly the backend's process"
    );
    assert_eq!(
        String::try_from(property(asked, "CollectMode").try_clone().expect("clones"))
            .expect("a string"),
        "inactive-or-failed"
    );
    assert_eq!(
        String::try_from(property(asked, "OOMPolicy").try_clone().expect("clones"))
            .expect("a string"),
        "continue",
        "a kernel OOM kill of one process must not stop the scope, and so the daemon in it"
    );
}

#[test]
fn a_memory_level_is_a_u64_property_in_bytes() {
    let served = Served::new(Answer::Job);

    start_within(&served.socket, &scope(Some(Mib::from(512))), PATIENCE).expect("accepted");

    let asked = served.asked();
    assert_eq!(
        u64::try_from(
            property(&asked[0], "MemoryHigh")
                .try_clone()
                .expect("clones")
        )
        .expect("a u64"),
        512 * 1024 * 1024
    );
}

#[test]
fn a_manager_that_answers_with_an_error_is_a_bus_error_that_says_why() {
    let served = Served::new(Answer::Error("Unit already exists, cannot be replaced"));

    let error = start_within(&served.socket, &scope(None), PATIENCE).expect_err("refused");

    assert!(matches!(error, ScopeError::Refused { .. }), "{error:?}");
    assert!(!error.is_expected_absence());
    assert!(
        error.to_string().contains("cannot be replaced"),
        "the manager's own words reach the event: {error}"
    );
}

#[test]
fn a_manager_that_never_answers_is_given_up_on_at_the_limit() {
    let (release, hold) = mpsc::channel::<()>();
    let served = Served::new(Answer::Hang(Mutex::new(hold)));

    let error = start_within(&served.socket, &scope(None), Duration::from_millis(300))
        .expect_err("no answer");

    assert!(matches!(error, ScopeError::TimedOut { .. }), "{error:?}");
    assert_eq!(
        error.to_string(),
        "the systemd user manager did not answer within 300 ms"
    );
    // let the fake manager's handler go, so that the server thread can end
    drop(release);
}

#[test]
fn no_socket_means_no_user_manager() {
    let temp = TempDir::new("scope-absent");
    let socket = temp.join("systemd/private");

    let error = start_within(&socket, &scope(None), PATIENCE).expect_err("absent");

    assert!(
        matches!(&error, ScopeError::Unavailable(Unavailable::NoUserManager { socket: s }) if *s == socket),
        "{error:?}"
    );
    assert!(error.is_expected_absence());
}

#[test]
fn a_socket_left_behind_by_a_manager_that_is_gone_is_absence_too() {
    let temp = TempDir::new("scope-stale");
    let socket: &Path = &temp.join("private");
    // bound and dropped: the file stays and nothing listens, as after a manager that was killed
    drop(UnixListener::bind(socket).expect("bound"));

    let error = start_within(socket, &scope(None), PATIENCE).expect_err("stale");

    assert!(error.is_expected_absence(), "{error:?}");
}

/// What a raw fake manager does after the handshake, in order.
enum Act {
    /// Reads one call (kept for the test) and writes these bytes.
    Reply(Vec<u8>),
    /// Keeps the connection open until the test lets go.
    Hold,
}

/// What a raw fake manager does with a connection.
enum Say {
    Script(Vec<Act>),
    RefuseAuth,
}

/// A fake manager that answers `AUTH` and the calls with bytes the test chose.
struct Raw {
    _temp: TempDir,
    socket: PathBuf,
    calls: Arc<Mutex<Vec<Vec<u8>>>>,
    release: Sender<()>,
    server: Option<JoinHandle<()>>,
}

impl Raw {
    fn new(say: Say) -> Self {
        let temp = TempDir::new("scope-raw");
        let socket = temp.join("private");
        let listener = UnixListener::bind(&socket).expect("a listening socket");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (release, released) = mpsc::channel::<()>();
        let kept = Arc::clone(&calls);
        // ends when the client has been answered or has gone; joined by `Drop`
        let server = std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                converse(stream, &say, &kept, &released);
            }
        });
        Self {
            _temp: temp,
            socket,
            calls,
            release,
            server: Some(server),
        }
    }

    fn replying(replies: Vec<Vec<u8>>) -> Self {
        Self::new(Say::Script(replies.into_iter().map(Act::Reply).collect()))
    }

    fn calls(&self) -> Vec<Vec<u8>> {
        self.calls.lock_recover().clone()
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // best effort: the server thread may have ended already
        let _ = self.release.send(());
        if let Some(server) = self.server.take() {
            // best effort: a server thread that panicked has told the test already
            let _ = server.join();
        }
    }
}

/// The server side of the handshake and then the script.
fn converse(
    mut stream: UnixStream,
    say: &Say,
    calls: &Mutex<Vec<Vec<u8>>>,
    released: &Receiver<()>,
) {
    let mut line = Vec::new();
    let mut byte = [0_u8];
    // the client starts with a NUL byte and a line; the line ends the handshake step
    while !line.ends_with(b"\r\n") {
        if stream.read_exact(&mut byte).is_err() {
            return;
        }
        line.push(byte[0]);
    }
    let Say::Script(script) = say else {
        // best effort: the client may have gone
        let _ = stream.write_all(b"REJECTED EXTERNAL\r\n");
        return;
    };
    // best effort: a client that went has nothing to be told
    let _ = stream.write_all(b"OK 0123456789abcdef0123456789abcdef\r\n");
    let mut begin = [0_u8; 7];
    if stream.read_exact(&mut begin).is_err() || &begin != b"BEGIN\r\n" {
        return;
    }
    for act in script {
        match act {
            Act::Reply(bytes) => {
                let Some(call) = read_call(&mut stream) else {
                    return;
                };
                calls.lock_recover().push(call);
                // best effort: a client that gave up has nothing to be told
                let _ = stream.write_all(bytes);
            }
            Act::Hold => {
                // best effort: a dropped sender is the release as well
                let _ = released.recv();
            }
        }
    }
}

/// One whole call, header and body, as the client wrote it.
fn read_call(stream: &mut UnixStream) -> Option<Vec<u8>> {
    let mut fixed = [0_u8; 16];
    stream.read_exact(&mut fixed).ok()?;
    let number =
        |at: usize| u32::from_le_bytes([fixed[at], fixed[at + 1], fixed[at + 2], fixed[at + 3]]);
    let rest = usize::try_from(number(12).next_multiple_of(8) + number(4)).ok()?;
    let mut call = fixed.to_vec();
    call.resize(16 + rest, 0);
    stream.read_exact(&mut call[16..]).ok()?;
    Some(call)
}

/// Marshalling for the replies: just enough of it.
struct Out {
    bytes: Vec<u8>,
    little: bool,
}

impl Out {
    fn new(little: bool) -> Self {
        Self {
            bytes: Vec::new(),
            little,
        }
    }

    fn pad(&mut self, boundary: usize) {
        while !self.bytes.len().is_multiple_of(boundary) {
            self.bytes.push(0);
        }
    }

    fn number(&mut self, value: u32) {
        self.pad(4);
        self.bytes.extend(if self.little {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        });
    }

    fn string(&mut self, text: &str) {
        self.number(u32::try_from(text.len()).expect("short"));
        self.bytes.extend(text.as_bytes());
        self.bytes.push(0);
    }

    fn signature(&mut self, text: &str) {
        self.bytes.push(u8::try_from(text.len()).expect("short"));
        self.bytes.extend(text.as_bytes());
        self.bytes.push(0);
    }

    fn field(&mut self, code: u8, signature: &str, write: impl FnOnce(&mut Self)) {
        self.pad(8);
        self.bytes.push(code);
        self.signature(signature);
        write(self);
    }
}

/// The parts of a reply a test may change: what a well-formed one has is the default.
struct Reply {
    kind: u8,
    little: bool,
    version: u8,
    serial: u32,
    error: Option<&'static str>,
    body_signature: &'static str,
    body: String,
    /// A header field of a type the protocol does not have, written before the reply serial.
    odd_field: bool,
}

impl Reply {
    fn returned(serial: u32) -> Self {
        Self {
            kind: 2,
            little: true,
            version: 1,
            serial,
            error: None,
            body_signature: "o",
            body: "/org/freedesktop/systemd1/job/7".to_owned(),
            odd_field: false,
        }
    }

    fn failed(serial: u32, name: &'static str, text: &str) -> Self {
        Self {
            kind: 3,
            error: Some(name),
            body_signature: "s",
            body: text.to_owned(),
            ..Self::returned(serial)
        }
    }

    /// A signal: it names no reply serial that anybody asked for.
    fn signal() -> Self {
        Self {
            kind: 4,
            ..Self::returned(999)
        }
    }

    /// The message as the manager writes it, stamped with the sender `org.freedesktop.systemd1`.
    fn bytes(&self) -> Vec<u8> {
        let mut body = Out::new(self.little);
        body.string(&self.body);
        let mut fields = Out::new(self.little);
        if self.odd_field {
            fields.field(99, "y", |out| out.bytes.push(1));
        }
        fields.field(5, "u", |out| out.number(self.serial));
        fields.field(7, "s", |out| out.string("org.freedesktop.systemd1"));
        if let Some(name) = self.error {
            fields.field(4, "s", |out| out.string(name));
        }
        fields.field(8, "g", |out| out.signature(self.body_signature));
        let word = |value: usize| {
            let value = u32::try_from(value).expect("short");
            if self.little {
                value.to_le_bytes()
            } else {
                value.to_be_bytes()
            }
        };
        let mut message = vec![
            if self.little { b'l' } else { b'B' },
            self.kind,
            0,
            self.version,
        ];
        message.extend(word(body.bytes.len()));
        message.extend(word(7));
        message.extend(word(fields.bytes.len()));
        message.extend(&fields.bytes);
        while !message.len().is_multiple_of(8) {
            message.push(0);
        }
        message.extend(&body.bytes);
        message
    }
}

fn job_reply() -> Vec<u8> {
    Reply::returned(1).bytes()
}

/// A header that promises `body` bytes of body and `fields` bytes of fields, and no more.
fn promising(body: u32, fields: u32) -> Vec<u8> {
    let mut header = vec![b'l', 2, 0, 1];
    header.extend(body.to_le_bytes());
    header.extend(7_u32.to_le_bytes());
    header.extend(fields.to_le_bytes());
    header
}

#[test]
fn a_reply_stamped_with_the_managers_well_known_name_is_understood() {
    let raw = Raw::replying(vec![job_reply()]);

    let dropped = start_within(&raw.socket, &scope(None), PATIENCE).expect("the manager accepted");

    assert_eq!(dropped, Vec::<&str>::new());
}

#[test]
fn an_error_reply_with_that_stamp_gives_the_name_and_the_text_of_the_error() {
    let raw = Raw::replying(vec![
        Reply::failed(
            1,
            "org.freedesktop.systemd1.UnitExists",
            "Unit inference-brain-backend-synthetic-model-31337.scope already exists.",
        )
        .bytes(),
    ]);

    let error = start_within(&raw.socket, &scope(None), PATIENCE).expect_err("refused");

    assert!(
        matches!(&error, ScopeError::Refused { name, message }
            if name == "org.freedesktop.systemd1.UnitExists" && message.contains("already exists")),
        "{error:?}"
    );
    assert!(!error.is_expected_absence());
    assert_eq!(
        raw.calls().len(),
        1,
        "an error that is not about a property is not retried"
    );
}

#[test]
fn many_messages_before_the_reply_are_skipped_within_a_byte_budget_and_not_a_count() {
    // a daemon-reload makes the manager send a signal for every unit it has
    let mut bytes: Vec<u8> = (0..200).flat_map(|_| Reply::signal().bytes()).collect();
    bytes.extend(job_reply());
    let raw = Raw::replying(vec![bytes]);

    start_within(&raw.socket, &scope(None), PATIENCE).expect("the reply after the signals");
}

#[test]
fn replies_in_big_endian_are_read_too() {
    let returned = Reply {
        little: false,
        ..Reply::returned(1)
    };
    let raw = Raw::replying(vec![returned.bytes()]);
    start_within(&raw.socket, &scope(None), PATIENCE).expect("a big-endian return");

    let failed = Reply {
        little: false,
        ..Reply::failed(1, "org.freedesktop.systemd1.NoSuchUnit", "no such unit")
    };
    let raw = Raw::replying(vec![failed.bytes()]);
    let error = start_within(&raw.socket, &scope(None), PATIENCE).expect_err("refused");
    assert!(
        matches!(&error, ScopeError::Refused { name, message }
            if name == "org.freedesktop.systemd1.NoSuchUnit" && message == "no such unit"),
        "{error:?}"
    );
}

#[test]
fn an_error_whose_body_is_not_a_string_has_a_name_and_no_text() {
    let failed = Reply {
        body_signature: "u",
        ..Reply::failed(1, "org.freedesktop.systemd1.Odd", "ignored")
    };
    let raw = Raw::replying(vec![failed.bytes()]);

    let error = start_within(&raw.socket, &scope(None), PATIENCE).expect_err("refused");

    assert!(
        matches!(&error, ScopeError::Refused { message, .. } if message.is_empty()),
        "{error:?}"
    );
}

#[test]
fn a_manager_that_does_not_know_a_property_is_asked_again_without_it() {
    for name in [
        "org.freedesktop.DBus.Error.PropertyReadOnly",
        "org.freedesktop.DBus.Error.InvalidArgs",
    ] {
        let raw = Raw::replying(vec![
            Reply::failed(
                1,
                name,
                "Cannot set property OOMPolicy, or unknown property.",
            )
            .bytes(),
            Reply::returned(2).bytes(),
        ]);

        let dropped = start_within(&raw.socket, &scope(None), PATIENCE).expect("the second call");

        assert_eq!(dropped, ["OOMPolicy"], "{name}");
        let calls = raw.calls();
        assert_eq!(calls.len(), 2, "{name}");
        let mentions = |call: &[u8]| call.windows(9).any(|window| window == b"OOMPolicy");
        assert!(mentions(&calls[0]), "the first call carries the property");
        assert!(!mentions(&calls[1]), "the second does not");
        assert!(
            calls[1].len() < calls[0].len(),
            "and is the same call otherwise"
        );
    }
}

#[test]
fn the_call_is_repeated_once_and_what_the_second_answers_is_reported() {
    let raw = Raw::replying(vec![
        Reply::failed(
            1,
            "org.freedesktop.DBus.Error.PropertyReadOnly",
            "unknown property",
        )
        .bytes(),
        Reply::failed(
            2,
            "org.freedesktop.DBus.Error.PropertyReadOnly",
            "still unknown",
        )
        .bytes(),
        job_reply(),
    ]);

    let error = start_within(&raw.socket, &scope(None), PATIENCE).expect_err("refused twice");

    assert!(
        matches!(&error, ScopeError::Refused { message, .. } if message == "still unknown"),
        "{error:?}"
    );
    assert_eq!(raw.calls().len(), 2, "never a third call");
}

#[test]
fn a_memory_level_stays_in_the_call_that_is_made_without_the_optional_properties() {
    let raw = Raw::replying(vec![
        Reply::failed(1, "org.freedesktop.DBus.Error.PropertyReadOnly", "unknown").bytes(),
        Reply::returned(2).bytes(),
    ]);

    start_within(&raw.socket, &scope(Some(Mib::from(512))), PATIENCE).expect("accepted");

    let calls = raw.calls();
    let mentions = |call: &[u8]| call.windows(10).any(|window| window == b"MemoryHigh");
    assert!(
        mentions(&calls[0]) && mentions(&calls[1]),
        "the level the person set is not optional"
    );
}

#[test]
fn a_manager_that_refuses_the_handshake_is_a_broken_conversation_not_an_absence() {
    let raw = Raw::new(Say::RefuseAuth);

    let error = start_within(&raw.socket, &scope(None), PATIENCE).expect_err("refused");

    assert!(matches!(error, ScopeError::Wire(_)), "{error:?}");
    assert!(error.to_string().contains("REJECTED"), "{error}");
}

#[test]
fn a_manager_that_closes_the_connection_or_sends_garbage_is_a_wire_failure() {
    for bytes in [Vec::new(), b"this is not a message at all".to_vec()] {
        let raw = Raw::replying(vec![bytes]);

        let error = start_within(&raw.socket, &scope(None), PATIENCE).expect_err("no reply");

        assert!(matches!(error, ScopeError::Wire(_)), "{error:?}");
        assert!(!error.is_expected_absence());
    }
}

#[test]
fn a_message_the_reader_cannot_trust_is_refused_before_it_is_read() {
    let wrong_version = Reply {
        version: 2,
        ..Reply::returned(1)
    };
    let odd_field = Reply {
        odd_field: true,
        ..Reply::returned(1)
    };
    for (what, bytes) in [
        ("a body of four gigabytes", promising(u32::MAX, 16)),
        ("fields of two megabytes", promising(8, 2 << 20)),
        ("a protocol version of 2", wrong_version.bytes()),
        (
            "a header field of a type the protocol has not",
            odd_field.bytes(),
        ),
    ] {
        let raw = Raw::replying(vec![bytes]);

        let error = start_within(&raw.socket, &scope(None), PATIENCE).expect_err(what);

        assert!(
            matches!(&error, ScopeError::Wire(source) if source.kind() == io::ErrorKind::InvalidData),
            "{what}: {error:?}"
        );
    }
}

#[test]
fn a_header_cut_short_by_a_manager_that_goes_quiet_ends_at_the_limit() {
    let raw = Raw::new(Say::Script(vec![
        Act::Reply(job_reply()[..5].to_vec()),
        Act::Hold,
    ]));

    let error = start_within(&raw.socket, &scope(None), Duration::from_millis(300))
        .expect_err("a reply that stops in its header");

    assert!(matches!(error, ScopeError::TimedOut { .. }), "{error:?}");
}

#[test]
fn the_deadline_of_the_call_is_the_deadline_of_every_read() {
    // Every read is armed with what is left of the one deadline, so a manager that keeps sending
    // a little cannot stretch it: once it has passed, bytes that are ready are not read either.
    let (client, mut server) = UnixStream::pair().expect("a pair of sockets");
    server.write_all(&[7_u8; 64]).expect("bytes are ready");
    let mut link = Link {
        stream: client,
        deadline: Instant::now() + PATIENCE,
    };
    let mut ready = [0_u8; 64];
    link.fill(&mut ready)
        .expect("bytes that are there are read in time");
    assert_eq!(ready, [7_u8; 64]);

    server.write_all(&[7_u8; 64]).expect("more bytes are ready");
    link.deadline = Instant::now()
        .checked_sub(Duration::from_millis(1))
        .expect("a moment ago");
    let error = link.fill(&mut ready).expect_err("the deadline has passed");

    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn the_properties_of_a_scope_are_the_same_for_every_role_and_the_optional_ones_can_be_left_out() {
    for role in [ScopeRole::Backend, ScopeRole::Daemon] {
        let scope = TransientScope::of(&ScopeRequest {
            role,
            label: "synthetic-model",
            pid: Pid::from(7),
            memory_high: None,
        });
        let names = |optional: bool| -> Vec<&str> {
            properties(&scope, optional)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };

        assert_eq!(
            names(true),
            ["Description", "PIDs", "CollectMode", "OOMPolicy"],
            "{role:?}"
        );
        assert_eq!(
            names(false),
            ["Description", "PIDs", "CollectMode"],
            "{role:?}"
        );
        assert!(
            properties(&scope, true)
                .iter()
                .any(|(name, value)| *name == "OOMPolicy"
                    && *value == zbus::zvariant::Value::from("continue")),
            "{role:?}"
        );
    }
}
