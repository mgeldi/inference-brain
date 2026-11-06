//! Task 7 (T-045, R-9, BC-10): parallel streams are admitted per slot.
//!
//! The ledger is a **gateway-side** count that sits **after** the hibernation gate's admission
//! (R-9): the gate and its counters stay the lifecycle authority, the serial native-cache rule is
//! untouched, and the ledger can only reduce concurrency. Capacity is the running launch's
//! `effective_slots`, as the routing view states them; a slot ticket lives as long as the
//! admission permit, which is to say until the backend's upstream EOF, and a client walking away
//! releases nothing.
//!
//! Four shapes of admission, all derived from the row's facts (`protocol::routing`, R-M3-41):
//!
//! - **pinned** — a backend whose capability declares `pin: true` (llama.cpp) **and** whose launch
//!   states two slots or more: the ledger hands out slot numbers. A client's `id_slot` in
//!   `0..count` pins that slot and rides the body as written; `-1`, `null` and an absent key ask
//!   the port to choose, and the lowest free number is spliced into the body; any other value is
//!   no pin and no rewrite, and the engine answers it (R-M3-44). A request that names a busy slot
//!   queues behind the stream that holds it, in the ledger's line (R-M3-44);
//! - **count** — an engine that places its own requests, which includes a pin-capable launch that
//!   states no count and one that states one slot: admitted by number, and its bodies are **never
//!   rewritten**;
//! - **emulated** — a pooled launch (the catalog's pool token and two slots or more, R-10): its
//!   slots are not equal, so the gateway's named quota ([`super::slots::EMULATED_QUOTA_SLOTS`])
//!   stands in for them, and the row and the event log say `emulated` (D-059);
//! - and no ledger at all for a launch that names no count: the port admits every stream, as it
//!   did before, because the ledger may only reduce concurrency and has nothing to reduce to.
//!
//! The line a request takes is its own: it leaves when the request is dropped, and the next place
//! is granted (R-M3-40). It is taken **after the gate has given the request its turn** (R-M3-49):
//! the ledger numbers no slot for a request the gate has not started, and a request that waits for
//! a slot counts as running in the gate; inside the line the places stand in the **gate's ticket**
//! order, so the line is served in the gate's order (R-M3-43). The ledger is epoch-ordered: a
//! claim of a launch the ledger has moved past ends at once with the gate's 503
//! `stale_authority`, and a demand of the standing epoch never discards the tickets and places
//! already in the ledger (R-M3-42). A switch fence taken over a ledger waiter counts it (R-9).
//!
//! The losses of a multi-slot launch survive the ledger (R-9): no slot-save, no snapshot, the
//! prompt cache off (`model_slots`, `DISABLES_PROMPT_CACHE`). What the ledger numbers rides the
//! body the host prepares from, so the archive's key follows the pin; a launch of one slot is
//! never pinned by the port, which is why the archive's `SlotNotZero` is a client's own number,
//! not the port's (`docs/hibernation.md`, R-M3-41).
//!
//! The gateway, the listener, the wire, the routing and the admission gate here are the real
//! ones: the backend is a fake that serves several streams at once and ends each one only when
//! the test releases it, so "held until upstream EOF" is observed on a socket, not simulated.

use super::accept_tests::recorded;
use super::core_tests::{HostFixture, host_fixture_holding};
use super::failure_tests::{admitted, body_of, connect, exchange, get, read_until_seen};
use super::hardening_tests::header_of;
use super::limits::Limits;
use super::routing_tests::{CREATED, SERVED_ANSWER, alpha_row, answering, json_answer, post};
use super::slots::EMULATED_QUOTA_SLOTS;
use super::*;
use crate::hibernation::{SwitchFence, SwitchFenced};
use crate::protocol::routing::{RoutingModel, RoutingView};
use crate::testkit::{PATIENCE, wait_until};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

/// The head of a streamed answer: chunked, and never read whole by the gateway.
const SSE_HEAD: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
/// The closing chunk of a streamed answer. Reaching it is upstream EOF, which is what the
/// ledger's ticket waits for.
const STREAM_EOF: &str = "0\r\n\r\n";

/// How long the pool holds a stream the test never ended. Every leg of every test here ends its
/// streams in milliseconds, so a grace of seconds is never reached by a working test and turns a
/// forgotten `end` into a fast failure instead of a `PATIENCE`-long socket (I-B, I-C).
const STREAM_GRACE: Duration = Duration::from_secs(5);

/// A streaming request naming `alpha`: `stream: true`, so the gateway relays the answer frame by
/// frame and reads none of it.
fn stream(prompt: &str) -> String {
    format!(r#"{{"model":"alpha","stream":true,"prompt":"{prompt}"}}"#)
}

/// The body the backend gets for `stream(prompt)` of a **pinned** launch: the routing has spliced
/// the served id in, and the `id_slot` is the one the ledger named (or the client did).
fn wire(prompt: &str, slot: u32) -> String {
    format!(r#"{{"model":"served-alpha","stream":true,"prompt":"{prompt}","id_slot":{slot}}}"#)
}

/// The same request, pinning slot `slot` in its own body. The value may be a number the launch
/// has none of, a string, `null` or `-1`: R-M3-44 is about what the port does with each of them.
fn stream_pinned(prompt: &str, slot: &str) -> String {
    format!(r#"{{"model":"alpha","stream":true,"prompt":"{prompt}","id_slot":{slot}}}"#)
}

/// The body the backend gets for `stream(prompt)` of a launch the port **does not** number: the
/// routing wrote its served id and nothing else, so this is the client's body with the routed name.
fn plain_wire(prompt: &str) -> String {
    format!(r#"{{"model":"served-alpha","stream":true,"prompt":"{prompt}"}}"#)
}

/// The same for a request that carried its own `id_slot`: the port wrote no number, so the pin in
/// the body is the client's own text.
fn pinned_wire(prompt: &str, slot: &str) -> String {
    format!(r#"{{"model":"served-alpha","stream":true,"prompt":"{prompt}","id_slot":{slot}}}"#)
}

/// How a fixture row states its slots: the shapes the row derives its `slot_admission` from,
/// written as data rather than as a pair of flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `pin: true`, a **stated** count of two or more, and a context split evenly: the ledger
    /// numbers the slots and writes the number it chose into a body that named none.
    Pinned,
    /// The catalog's pool token, `pin: true` and a shared pool: the gateway's quota stands in.
    Pool,
    /// `pin: false` and a stated count: an engine that places its own requests (R-M3-44).
    Count,
    /// No count stated: the port names no capacity.
    Unbounded,
}

/// The row of the model the fixture's launch runs, with slot facts of the test's choosing: the
/// loaded row of the published view is what the ledger reads its capacity from.
fn row(slots: Option<u32>, shape: Shape) -> RoutingModel {
    RoutingModel {
        parallel_slots: slots,
        slot_context: slots.map(|count| 4096 / count),
        effective_slots: slots,
        slot_policy: match shape {
            Shape::Pinned | Shape::Count => Some("split_evenly".to_owned()),
            Shape::Pool => Some("shared_pool".to_owned()),
            Shape::Unbounded => None,
        },
        pin: matches!(shape, Shape::Pinned | Shape::Pool),
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: matches!(shape, Shape::Pool),
        ..alpha_row(true)
    }
}

/// A pinned launch of `slots` slots, no pool token: the ledger hands out slot numbers and splices
/// `id_slot` into the body.
fn pinned_row(slots: u32) -> RoutingModel {
    row(Some(slots), Shape::Pinned)
}

/// A worker pool of `slots` slots: the catalog's pool token, `pin: true`, and a shared context —
/// slots that are not equal, so the gateway's quota stands in for them (D-059).
fn pool_row(slots: u32) -> RoutingModel {
    row(Some(slots), Shape::Pool)
}

/// A launch that states no count: the port has no capacity to name and admits every stream.
fn unbounded_row() -> RoutingModel {
    row(None, Shape::Unbounded)
}

/// A launch of `slots` slots on an engine that places its own requests (`pin: false`): admitted by
/// count, a client's `id_slot` names the ledger nothing, and no body is rewritten (R-M3-44).
fn count_row(slots: u32) -> RoutingModel {
    row(Some(slots), Shape::Count)
}

/// A **pin-capable** launch that states no count: the engine's own default of `defaulted` slots is
/// the only number the row carries, and the port has nothing it was told to number (R-M3-41). The
/// pair `parallel_slots: None` and `effective_slots: Some(defaulted)` is what a llama.cpp row
/// without `-np` publishes, and the conversation cache is live on such a launch.
fn unstated_pin_row(defaulted: u32) -> RoutingModel {
    RoutingModel {
        parallel_slots: None,
        slot_context: None,
        effective_slots: Some(defaulted),
        slot_policy: Some("split_evenly".to_owned()),
        pin: true,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        ..alpha_row(true)
    }
}

/// A gateway whose published view names the fixture's model loaded under `model`, in the epoch of
/// the launch its gate runs.
fn slot_fixture(model: RoutingModel, limits: Limits) -> HostFixture {
    let fixture = host_fixture_holding(limits, "alpha", None);
    let epoch = fixture.1.epoch();
    fixture.5.publish_routing_view(Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![model],
    }));
    fixture
}

// ---- the fake pool backend -----------------------------------------------------------------

/// A backend that serves several streams at once. Every connection it accepts gets the streamed
/// head and one chunk naming the body it read, and its answer ends — upstream EOF — only when the
/// test releases it. So the number of connections the pool has accepted is the number of requests
/// the port let through to the model, and a stream the pool has not released is a stream the
/// model is still computing.
pub(super) struct Pool {
    accepted: Arc<AtomicUsize>,
    bodies: Arc<Mutex<Vec<String>>>,
    /// One gate per stream, in the order the pool took them: the oldest stream ends first, and a
    /// test may name the one it wants ended. An ended stream's slot is emptied, so the indices a
    /// test names are the pool's accept order for the whole run.
    gates: Arc<Mutex<Vec<Option<Sender<()>>>>>,
}

impl Pool {
    /// How many connections the pool has taken.
    fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }

    /// The bodies of the first `count` requests the pool read, in the order it read them.
    fn bodies(&self, count: usize) -> Vec<String> {
        crate::testkit::wait_for_describing("the pool to read the request", PATIENCE, || {
            let read = self.bodies.lock_recover().clone();
            if read.len() >= count {
                return Ok(read[..count].to_vec());
            }
            Err(format!(
                "the pool has read {} of {count} bodies",
                read.len()
            ))
        })
    }

    /// Ends `count` answers at their upstream EOF, oldest stream first.
    fn release(&self, count: usize) {
        for gate in self.running_gates(count) {
            // best effort: a gate whose stream is gone ends nothing
            let _ = gate.send(());
        }
    }

    /// The gates of the `count` oldest streams still running, taken so that no stream is ended
    /// twice and the pool's accept order stays the index a test names.
    fn running_gates(&self, count: usize) -> Vec<Sender<()>> {
        self.gates
            .lock_recover()
            .iter_mut()
            .filter_map(|slot| slot.take())
            .take(count)
            .collect()
    }

    /// Ends the answer of the stream the pool took at `index`, in the pool's accept order: the
    /// test that reads a client's whole answer must end **that** stream, and the oldest running
    /// one is not it.
    fn end(&self, index: usize) {
        for gate in self.take_gates(index..=index) {
            // best effort: a gate whose stream is gone ends nothing
            let _ = gate.send(());
        }
    }

    /// The gates of the streams in `range`, emptied out of the pool: what a `send` ends, once.
    fn take_gates(&self, range: std::ops::RangeInclusive<usize>) -> Vec<Sender<()>> {
        let mut gates = self.gates.lock_recover();
        range
            .filter_map(|index| gates.get_mut(index).and_then(Option::take))
            .collect()
    }
}

/// The pool ends every stream it is holding when the test's pool is dropped: a gate the test
/// forgot to end costs its client the pool's own grace, not the 30 s of a stream that outlived the
/// test that was waiting on it (I-B, I-C).
impl Drop for Pool {
    fn drop(&mut self) {
        for gate in self.gates.lock_recover().iter_mut() {
            if let Some(gate) = gate.take() {
                // best effort: a gate whose stream is gone ends nothing
                let _ = gate.send(());
            }
        }
    }
}

/// The pool listening on the gateway's private port.
fn pool(private: Port) -> Pool {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let gates: Arc<Mutex<Vec<Option<Sender<()>>>>> = Arc::new(Mutex::new(Vec::new()));
    let counting = Arc::clone(&accepted);
    let reading = Arc::clone(&bodies);
    let gating = Arc::clone(&gates);
    let _accepting = std::thread::spawn(move || {
        // The loop ends with the test process: it is the backend of a fixture gateway, and it
        // accepts until the listener's port is closed.
        loop {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let bodies = Arc::clone(&reading);
            let gates = Arc::clone(&gating);
            let (release, released) = channel();
            // The gate of the stream is in the pool's hands **before** the connection is counted
            // (m7): a test that sees a dial and ends the stream of that index finds a gate, and
            // ends the stream it meant to.
            gates.lock_recover().push(Some(release));
            counting.fetch_add(1, Ordering::SeqCst);
            let _serving = std::thread::spawn(move || serve_stream(stream, bodies, released));
        }
    });
    Pool {
        accepted,
        bodies,
        gates,
    }
}

/// One stream of the fake pool: read the request, answer it as a stream whose one chunk is the
/// body it read, and write the closing chunk only when the test releases it. Upstream EOF is the
/// test's to grant, which is what the ledger's ticket waits for.
#[allow(clippy::needless_pass_by_value)] // why: each value is moved into the stream's own thread
fn serve_stream(
    mut stream: std::net::TcpStream,
    bodies: Arc<Mutex<Vec<String>>>,
    released: Receiver<()>,
) {
    stream.set_read_timeout(Some(PATIENCE)).ok();
    let request = crate::testkit::read_stream_request(&mut stream);
    let body = String::from_utf8_lossy(&request.1).into_owned();
    bodies.lock_recover().push(body.clone());
    let chunk = format!("data: {body}\n\n");
    let answer = format!("{SSE_HEAD}{:x}\r\n{chunk}\r\n", chunk.len());
    if stream.write_all(answer.as_bytes()).is_err() {
        return;
    }
    let _ = stream.flush();
    // Upstream EOF when the test says so, which is when the model is done. The grace is well
    // inside `PATIENCE` (I-B, I-C): a stream a test forgot to end costs it a third of the wait,
    // and the pool's own drop ends it at the end of the test, so a forgotten `end` is a failing
    // assertion and never a 30 s socket.
    if released.recv_timeout(STREAM_GRACE).is_err() {
        return;
    }
    let _ = stream.write_all(STREAM_EOF.as_bytes());
    let _ = stream.flush();
}

/// Waits for the pool to have dialed `want` streams, and says what the ledger is doing when it
/// has not: the count that is running, the count that is waiting, and the slots that are taken.
fn describe_dial(pool: &Pool, gateway: &GatewayPorts, public: Port, want: usize, what: &str) {
    crate::testkit::wait_for_describing(what, PATIENCE, || {
        let dialed = pool.accepted();
        if dialed == want {
            return Ok(());
        }
        Err(format!(
            "the pool dialed {dialed} of {want}: running {}, waiting {}, taken {:?}",
            gateway.slot_running(public),
            gateway.slot_waiting(public),
            gateway.slot_taken(public)
        ))
    });
}

// ---- the clients ---------------------------------------------------------------------------

/// A `POST` of a body that is **not** JSON, in the shape of a route that never carried one: the
/// port reads no name out of it, forwards it as it came, and is left with a body it cannot write a
/// slot number into.
fn text_request(path: &str, body: &str) -> Vec<u8> {
    format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// The request a client of this port writes: a `POST` of a JSON body, closing its connection
/// when the answer is over.
fn post_request(path: &str, body: &str) -> Vec<u8> {
    format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// One request from a thread of the test, answered in full: for a request that has to wait for a
/// slot, whose answer the test reads after it releases the stream that held one.
fn ask(public: Port, body: &str) -> std::thread::JoinHandle<String> {
    let body = body.to_owned();
    std::thread::spawn(move || exchange(public, &post_request("/v1/chat/completions", &body)))
}

/// A client that streams: it sends `body`, waits for the first chunk of the answer, and keeps the
/// connection open until the test tells it to walk away — in which case it reads no more, and its
/// own end of the connection is what closes, not the backend's.
struct Client {
    started: Receiver<bool>,
    stop: Sender<()>,
    answer: std::thread::JoinHandle<Vec<u8>>,
}

impl Client {
    /// Sends the request and waits until the answer's first chunk is on its way.
    fn reading(public: Port, body: &str) -> Self {
        Client::bytes(public, &post_request("/v1/chat/completions", body))
    }

    /// The same over the whole request as its client wrote it, head and all: for a body of another
    /// content type, which the port reads no name out of and forwards as it came.
    fn bytes(public: Port, request: &[u8]) -> Self {
        let client = stream_client(public, request);
        client
            .started
            .recv_timeout(PATIENCE)
            .expect("the stream never began");
        client
    }

    /// Stops reading and closes its connection, leaving the backend to finish what it was told.
    fn walk_away(self) {
        // best effort: a client that is already gone needs no stop
        let _ = self.stop.send(());
        let _ = self.answer.join();
    }
}

fn stream_client(public: Port, request: &[u8]) -> Client {
    let (started, arrived) = channel();
    let (stop, stopping) = channel();
    let request = request.to_vec();
    let answer = std::thread::spawn(move || {
        let mut client = connect(public);
        client.write_all(&request).unwrap();
        let mut received = Vec::new();
        read_until_seen(&mut client, &mut received, b"data: ");
        // best effort: a test that stopped asking needs no report
        let _ = started.send(true);
        // The client keeps the connection open, reading what the backend sends, until the test
        // says to walk away. A read that times out is the stream staying open, not a failure.
        client.set_read_timeout(Some(Duration::from_secs(2))).ok();
        let mut chunk = [0u8; 4096];
        loop {
            if stopping.try_recv().is_ok() {
                break;
            }
            match client.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => received.extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
        received
    });
    Client {
        started: arrived,
        stop,
        answer,
    }
}

/// The row of the port's own list whose `model_key` is `key`.
fn row_of(body: &serde_json::Value, key: &str) -> serde_json::Value {
    body["data"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|row| row["model_key"] == key)
        .cloned()
        .unwrap()
}

// ---- the tests ------------------------------------------------------------------------------

/// BC-10, T-045: two streams on a two-slot pool are at the model together. The ledger's capacity
/// is the running launch's `effective_slots`, so a pool of two admits two, and the pool sees two
/// connections while both are computing. An emulated quota names no slot, so no body is rewritten.
#[test]
fn two_streams_on_a_two_slot_pool_run_together() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pool_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));

    assert_eq!(pool.accepted(), 2, "both streams are at the model");
    assert_eq!(gateway.slot_running(public), 2);
    assert_eq!(gateway.slot_waiting(public), 0);
    for body in pool.bodies(2) {
        assert!(
            !body.contains("id_slot"),
            "the emulated quota names no slot: {body}"
        );
    }
    // Both clients are reading their own answer: `Client::reading` returns only once the first
    // chunk of that stream has arrived on the connection that asked for it.
    pool.release(2);
    let _ = first.answer.join();
    let _ = second.answer.join();
    wait_until("both slots to come free", PATIENCE, || {
        gateway.slot_running(public) == 0
    });
}

/// A third stream on a two-slot pool waits: the ledger holds it — no connection to the model, no
/// answer to the client — until a slot comes free, and then it is served on the place it was
/// given. The gate sees it in its queue the whole time (R-9: the ledger sits after admission).
#[test]
fn a_third_stream_on_a_two_slot_pool_waits() {
    let (_host, admission, _clock, public, private, gateway) =
        slot_fixture(pool_row(2), Limits::DEFAULT);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    assert_eq!(gateway.slot_running(public), 2, "the pool is full");

    let third = ask(public, &stream("third"));

    wait_until("the third stream to queue", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });
    assert_eq!(
        pool.accepted(),
        2,
        "a full ledger dials the model no third time"
    );
    assert_eq!(
        admitted(&admission),
        3,
        "the gate holds the queued request's ticket: the ledger is downstream of it"
    );

    // The freed slot dials the third: the stream the queue was waiting for is at the model, and
    // the line to end is then [second, third].
    pool.release(1);
    let _ = first.answer.join();
    describe_dial(&pool, &gateway, public, 3, "the freed slot dials the third");
    pool.release(2);
    let _ = second.answer.join();
    let answer = third.join().unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains("data: "), "{answer}");
    wait_until("the ledger to empty", PATIENCE, || {
        gateway.slot_running(public) == 0 && gateway.slot_waiting(public) == 0
    });
}

/// The pin of a backend that declares `pin: true`: a request that names `id_slot` occupies **that**
/// slot, and the body the model gets is the client's own, with its pin in it. The slot the request
/// did not name stays free for the next one, which the ledger numbers into its body.
#[test]
fn a_pinned_id_slot_occupies_the_slot_it_names() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let pinned = Client::reading(public, &stream_pinned("mine", "1"));

    assert_eq!(
        gateway.slot_taken(public),
        vec![1],
        "the pin is the slot it names, not the lowest free one"
    );
    assert_eq!(
        pool.bodies(1)[0],
        wire("mine", 1),
        "the slot the client named is sent as the client wrote it"
    );

    let next = Client::reading(public, &stream("lowest"));

    assert_eq!(gateway.slot_taken(public), vec![0, 1]);
    assert_eq!(
        pool.bodies(2)[1],
        wire("lowest", 0),
        "an unpinned request takes the lowest free slot, and its `id_slot` is in the body"
    );
    pool.release(2);
    let _ = pinned.answer.join();
    let _ = next.answer.join();
}

/// A pinned slot that a live stream holds is a queue, not a refusal: the request that names it
/// waits, and is served on that same slot when the stream ends. The queue is **FIFO inside the
/// ledger**: a request behind it takes no free slot ahead of the one that is waiting for its own.
#[test]
fn a_pinned_slot_taken_by_a_live_stream_queues() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let holder = Client::reading(public, &stream("holder"));
    wait_until("the holder to take slot 0", PATIENCE, || {
        gateway.slot_taken(public) == vec![0]
    });

    let pinned = ask(public, &stream_pinned("waits", "0"));

    wait_until("the pinned request to queue", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });
    assert_eq!(
        pool.accepted(),
        1,
        "the slot it names is busy: the request is not dialed"
    );

    // A request that named no slot waits behind the one that is waiting for its own: the line is
    // served in order, and slot 1 being free is no reason to jump the pin's queue.
    let later = ask(public, &stream("later"));
    wait_until("the later request to queue too", PATIENCE, || {
        gateway.slot_waiting(public) == 2
    });
    assert_eq!(
        pool.accepted(),
        1,
        "nothing runs ahead of the request that is waiting for its slot"
    );

    // The holder's EOF frees its slot, and the line is then served in order: the pin takes the
    // slot it named, and the request behind it takes the next free one. The three bodies are read
    // as a set, because the order the pool takes two connections in is not the ledger's doing.
    pool.release(1);
    let _ = holder.answer.join();
    describe_dial(&pool, &gateway, public, 3, "the freed slot dials the line");
    let bodies = pool.bodies(3);
    assert!(
        bodies.contains(&wire("waits", 0)),
        "the queue is served on the slot it asked for: {bodies:?}"
    );
    assert!(
        bodies.contains(&wire("later", 1)),
        "the request behind it takes the next free slot, not the one it is waiting for: {bodies:?}"
    );
    pool.release(2);
    let answer = pinned.join().unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let answer = later.join().unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    wait_until("the ledger to empty", PATIENCE, || {
        gateway.slot_running(public) == 0
    });
}

/// The ticket is released at **upstream** EOF, the lifetime of the admission permit (R-9): a
/// client that stops reading, and closes, keeps its place on the model, because only the backend
/// finishing proves that the model stopped computing.
#[test]
fn the_slot_is_held_until_upstream_eof() {
    let (_host, admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);
    let client = Client::reading(public, &stream("mine"));
    assert_eq!(gateway.slot_running(public), 1, "the stream holds a slot");

    client.walk_away();
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        gateway.slot_running(public),
        1,
        "a client that walked away releases no slot: the model is still computing"
    );
    assert_eq!(
        admitted(&admission),
        1,
        "and the gate still counts the request"
    );

    pool.release(1);
    wait_until("the slot to come free at upstream EOF", PATIENCE, || {
        gateway.slot_running(public) == 0
    });
    wait_until("the gate to see it end", PATIENCE, || {
        admitted(&admission) == 0
    });
}

/// The slot the ledger named reaches the host **in the body it prepares the conversation key
/// from**: `id_slot` is one of the sampling options the archive builds its request key without
/// (`conversation_cache.rs`, `SAMPLING_OPTIONS`), so the pin rides the identity door, and a slot
/// the archive has none of is its own refusal (`SlotNotZero`). The port asks for the context of
/// every request it forwards to a routed model, and the ledger invents nothing to save: it names a
/// number and writes it into the body, and the archive's rules then apply to what it is given.
///
/// That a launch of several slots saves **no** slot state at all is not this port's to observe: the
/// gateway's fixture host has no archive and no cache, and answers every preparation with nothing,
/// so an assertion that its `completions` are empty, or that a directory nobody was handed is
/// unwritten, is true of any implementation. The property belongs to the daemon that reads the
/// launch's facts, and it is pinned there: `all_backend_and_parallel_flag_variants_qualify_only_the_
/// real_single_slot` (`model_slots`) and the `single_slot` filter of
/// `Supervisor::conversation_launch_for_request`, with the pool's own losses in
/// `prompt_cache::multi_slot_tests`. The test is named for what it proves (I5).
#[test]
fn a_multi_slot_launch_carries_the_ledgers_slot_to_the_host() {
    let (host, _admission, _clock, public, private, _gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let answer = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"alpha","messages":[{"role":"user","content":"hi"}],"max_tokens":8}"#,
    );

    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert_eq!(
        host.prepare_calls(),
        1,
        "the port asked the host for the request's context"
    );
    assert!(
        host.request_bodies()[0].contains(r#""id_slot":0"#),
        "the slot the ledger named reaches the host: the archive's key follows the pin, {:?}",
        host.request_bodies()
    );
    let _ = arrived;
    backend.join().unwrap();
}

/// D-059, BC-10: the unequal slots of a pooled launch are stood in for by the gateway's named
/// quota, and **the row says so**: the public row of a pool carries `slot_admission: "emulated"`,
/// and the event log says the same in its own row. The cap is the gateway's, not the launch's: a
/// pool that states eight slots is admitted to the quota's number.
#[test]
fn the_emulated_quota_is_marked_in_the_row() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pool_row(8), Limits::DEFAULT);

    let listing = get(public, "/v1/models");
    let row = row_of(&body_of(&listing), "alpha");
    assert_eq!(
        row["worker_pool"], true,
        "the pool token and a stated count of slots, as BC-07 states"
    );
    assert_eq!(row["effective_slots"], 8, "the launch's own count");
    assert_eq!(
        row["slot_admission"], "emulated",
        "{listing}: the quota stands in for slots that are not equal"
    );

    let pool = pool(private);
    let mut clients = Vec::new();
    for index in 0..EMULATED_QUOTA_SLOTS {
        clients.push(Client::reading(public, &stream(&format!("s{index}"))));
    }
    assert_eq!(
        gateway.slot_capacity(public),
        Some(usize::try_from(EMULATED_QUOTA_SLOTS).unwrap()),
        "the quota, not the launch's eight, is what the ledger admits"
    );
    let queued = ask(public, &stream("fifth"));
    wait_until("the fifth to queue", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });
    let events = recorded(&gateway, "gateway_slots_admitted");
    assert!(
        events
            .iter()
            .any(|event| event.contains("emulated") && event.contains("quota")),
        "the event row says the quota is emulated: {events:?}"
    );
    pool.release(usize::try_from(EMULATED_QUOTA_SLOTS).unwrap());
    for client in clients {
        let _ = client.answer.join();
    }
    // The freed quota dials the fifth, and its own release is what ends its answer.
    describe_dial(
        &pool,
        &gateway,
        public,
        1 + EMULATED_QUOTA_SLOTS as usize,
        "the freed quota dials the fifth",
    );
    pool.release(1);
    let answer = queued.join().unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    wait_until("the quota to come back to none", PATIENCE, || {
        gateway.slot_running(public) == 0
    });
}

/// The ledger is **downstream** of the gate and never a replacement for it (R-9): every request
/// the ledger admitted is a request the hibernation gate counts, a queued one too, and the
/// lifecycle authority — a manual unload — is refused by the gate while they run. The serial
/// native-cache rule of the gate is untouched by any of this.
#[test]
fn the_admission_gate_sees_every_running_request() {
    let (_host, admission, _clock, public, private, gateway) =
        slot_fixture(pool_row(2), Limits::DEFAULT);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    assert_eq!(
        admitted(&admission),
        2,
        "the gate counts every stream the ledger admitted"
    );

    let queued = ask(public, &stream("third"));
    wait_until("the third to queue at the ledger", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });
    assert_eq!(
        admitted(&admission),
        3,
        "a request the ledger holds is admitted at the gate all the same"
    );
    assert!(
        matches!(
            admission.reserve_manual_unload(),
            Err(crate::hibernation::ManualUnloadRejection::InferenceBusy)
        ),
        "the gate, not the ledger, is the lifecycle authority"
    );

    pool.release(1);
    let _ = first.answer.join();
    // The freed slot dials the queued request: it is the third stream the pool serves, and its
    // own EOF is what gives the gate its last request back.
    describe_dial(
        &pool,
        &gateway,
        public,
        3,
        "the freed slot dials the queued request",
    );
    pool.release(2);
    let _ = second.answer.join();
    let answer = queued.join().unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    wait_until("the gate to see none running", PATIENCE, || {
        admitted(&admission) == 0
    });
}

/// The answer of a full ledger with no place left in its line: 503 with `Retry-After: 1`, the
/// capacity hint every other cap of this port gives (BC-10). A slot is soon free; the request is
/// not queued into a second one.
#[test]
fn a_request_over_the_ledgers_line_is_refused_with_the_capacity_hint() {
    let limits = Limits {
        slot_queue: 0,
        ..Limits::DEFAULT
    };
    let (_host, _admission, _clock, public, private, gateway) = slot_fixture(pool_row(2), limits);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    assert_eq!(gateway.slot_running(public), 2, "the pool is full");

    let answer = post(public, "/v1/chat/completions", &stream("third"));

    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "slots_full",
        "{answer}: the ledger is the capacity that is full"
    );
    assert_eq!(
        header_of(&answer, "retry-after").as_deref(),
        Some("1"),
        "{answer}: the capacity hint, one second, as every cap of this port gives"
    );
    assert_eq!(
        gateway.slot_waiting(public),
        0,
        "a request with no place in the line is refused, not queued"
    );
    pool.release(2);
    let _ = first.answer.join();
    let _ = second.answer.join();
}

/// A launch that states no slot count gives the ledger no capacity to name, so it reduces nothing:
/// every stream is admitted, as it was before the ledger. The ledger may only narrow concurrency,
/// never invent a limit the launch does not state.
#[test]
fn a_launch_that_states_no_slot_count_runs_every_stream() {
    let (_host, admission, _clock, public, private, gateway) =
        slot_fixture(unbounded_row(), Limits::DEFAULT);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    let third = Client::reading(public, &stream("third"));

    assert!(
        gateway.slot_capacity(public).is_none(),
        "no stated count, no capacity"
    );
    assert_eq!(pool.accepted(), 3, "all three are at the model at once");
    assert_eq!(admitted(&admission), 3);
    for body in pool.bodies(3) {
        assert!(
            !body.contains("id_slot"),
            "and no body is rewritten: {body}"
        );
    }
    pool.release(3);
    for client in [first, second, third] {
        let _ = client.answer.join();
    }
}

// ---- the fix round of Task 7 (R-M3-40, R-M3-41, R-M3-42) -----------------------------------

/// R-M3-40 (C1): a place in the line is the waiting request's own, and it leaves the line when the
/// request is dropped — here, a client that sends its request and closes its connection. hyper
/// drops the service future at the `.await` of the ledger's wait (the same rule the gate relies on
/// in `cancellation_during_prefill_headers_keeps_admission_until_upstream_finishes`), and the
/// guard gives the place back, so the line keeps moving. A ghost place at the front of the line
/// stopped every later request of the endpoint until its launch moved on.
#[test]
fn a_queued_request_that_goes_away_leaves_the_line_moving() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    assert_eq!(
        gateway.slot_running(public),
        2,
        "both slots are at the model"
    );
    let queued = ask(public, &stream("queued"));
    wait_until("the third request to queue", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });

    // The client that gives up: its request is sent, and the connection is closed once the test
    // has seen the place **in** the line — a place that never arrived would leave a line of one
    // all the same, and the check below is of a place that was taken and given back (m6).
    let mut gone = connect(public);
    gone.write_all(&post_request("/v1/chat/completions", &stream("abandoned")))
        .expect("the abandoned request reached the port");
    wait_until("the abandoned request to join the line", PATIENCE, || {
        gateway.slot_waiting(public) == 2
    });
    drop(gone);

    wait_until("the abandoned request to leave the line", PATIENCE, || {
        gateway.slot_waiting(public) == 1 && gateway.slot_line(public).len() == 1
    });
    assert_eq!(
        gateway.slot_running(public),
        2,
        "and the two streams at the model keep their places"
    );

    // The line moves: the EOF of the first stream dials the request that stayed, and the EOF of
    // that one dials the request behind the ghost — with the ghost standing, it never was, and it
    // ended in the 504 of a 1800 s wait.
    let later = ask(public, &stream("later"));
    pool.end(0);
    let _ = first.answer.join();
    describe_dial(
        &pool,
        &gateway,
        public,
        3,
        "the freed slot dials the queued request",
    );
    pool.end(1);
    let _ = second.answer.join();
    describe_dial(
        &pool,
        &gateway,
        public,
        4,
        "the line moves for the request behind it",
    );
    pool.end(2);
    let answer = queued.join().expect("the queued request answered");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    pool.end(3);
    let answer = later.join().expect("the later request answered");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    wait_until("the ledger to empty", PATIENCE, || {
        gateway.slot_running(public) == 0 && gateway.slot_waiting(public) == 0
    });
}

/// R-M3-40, the bound of the line: a request that would stand behind more than `slot_queue`
/// waiting places is refused at once, 503 `slots_full` with the capacity hint, and it never takes
/// a place. The bound is the line's, not the slots': the request that can be served at once is
/// never refused for the length of the line, which the first leg below states.
#[test]
fn a_full_line_refuses_at_once_and_a_request_it_can_serve_does_not() {
    let limits = Limits {
        slot_queue: 1,
        ..Limits::DEFAULT
    };
    let (_host, _admission, _clock, public, private, gateway) = slot_fixture(pinned_row(2), limits);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    assert_eq!(gateway.slot_running(public), 2, "the launch is full");
    let queued = ask(public, &stream("queued"));
    wait_until("the line to take its one place", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });

    let answer = post(public, "/v1/chat/completions", &stream("over"));

    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "slots_full",
        "{answer}: the line, not the slots, is what is full"
    );
    assert_eq!(
        header_of(&answer, "retry-after").as_deref(),
        Some("1"),
        "{answer}: the capacity hint, one second"
    );
    assert_eq!(
        gateway.slot_waiting(public),
        1,
        "the refused request took no place in the line"
    );

    // The line's one place is served in order: the slot the first stream gives back is the queued
    // request's, and it is dialed.
    pool.release(1);
    let _ = first.answer.join();
    describe_dial(
        &pool,
        &gateway,
        public,
        3,
        "the freed slot dials the line's one place",
    );
    // And only then the second place comes free, **before** the request that may be served on it
    // is asked for (I-B): with both places running the leg below would stand in the line, and the
    // test would pass on the 30 s of a stream nobody ended.
    pool.end(1);
    let _ = second.answer.join();
    wait_until("the second place to come free", PATIENCE, || {
        gateway.slot_running(public) == 1
    });
    let served = Client::reading(public, &stream("served"));
    describe_dial(
        &pool,
        &gateway,
        public,
        4,
        "a request the ledger can serve at once is not refused for the length of the line",
    );
    assert_eq!(
        gateway.slot_waiting(public),
        0,
        "the served request is served at once: it stands in no line"
    );
    pool.end(2);
    let answer = queued.join().expect("the queued request answered");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    pool.end(3);
    let received = served.answer.join().expect("the served request answered");
    let answer = String::from_utf8_lossy(&received).into_owned();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
}

/// R-M3-41: a backend that declares `pin: true` is **not** pinned by the port when its launch
/// states no count. The engine's default is a number the launch never stated: the row reads
/// `count`, the ledger admits by that number, and no byte of any body moves — the conversation
/// cache of such a launch is live, and a slot number written into a request of it is the archive's
/// own refusal (`SlotNotZero`), which is the lifecycle regression this rule ends.
#[test]
fn a_pin_capable_launch_that_states_no_count_rewrites_no_body() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(unstated_pin_row(4), Limits::DEFAULT);
    let listing = get(public, "/v1/models");
    assert_eq!(
        row_of(&body_of(&listing), "alpha")["slot_admission"],
        "count",
        "{listing}: the engine's default is not a count the port numbers"
    );
    let pool = pool(private);

    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));

    assert_eq!(
        gateway.slot_capacity(public),
        Some(4),
        "the capacity is the count the launch runs, stated by the engine"
    );
    assert_eq!(
        pool.accepted(),
        2,
        "both requests are at the model at once: the count admits by number"
    );
    let bodies = pool.bodies(2);
    assert!(
        bodies.contains(&plain_wire("first")),
        "the first body is the client's: {bodies:?}"
    );
    assert!(
        bodies.contains(&plain_wire("second")),
        "and the second is the client's too: no `id_slot` is spliced into a body of this launch"
    );

    // A client that writes its own `id_slot` to a `Count` launch: the number means nothing to the
    // ledger, and the port leaves the body as it came (R-M3-44).
    let named = Client::reading(public, &stream_pinned("mine", "1"));
    let bodies = pool.bodies(3);
    assert!(
        bodies.contains(&pinned_wire("mine", "1")),
        "the client's pin rides the body untouched: {bodies:?}"
    );
    assert_eq!(
        gateway.slot_running(public),
        3,
        "and it is counted against the count, not numbered"
    );
    pool.release(3);
    for client in [first, second, named] {
        let _ = client.answer.join();
    }
}

/// R-M3-42: a launch that moves on ends the requests the ledger was holding **at once**, with the
/// gate's own stale-epoch cancellation — the same 503 `stale_authority` `RequestPermit::try_start`
/// answers — and the place each one took leaves the line with it. Before this rule a waiter of the
/// old launch sat in the line, holding its **started** gate ticket, for the whole 1800 s of the
/// queue: that ticket blocked the idle sleep, a manual unload and the dwell's idle test.
#[test]
fn a_launch_that_moves_on_ends_a_queued_request_at_once() {
    let (_host, admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    let queued = ask(public, &stream("queued"));
    wait_until("the third request to queue", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });
    assert_eq!(
        admission.admitted_requests(),
        3,
        "the gate holds the queued request's ticket while the ledger waits"
    );
    let epoch = admission.epoch();

    // The launch moves on under it: a new generation is installed and becomes ready.
    let mut next = admission
        .target()
        .expect("the fixture launch is remembered");
    assert_ne!(
        next.command.model_key, "replacement",
        "the move is a new launch"
    );
    next.command.model_key = "replacement".into();
    admission.loading(next);
    admission.mark_ready();
    assert_ne!(admission.epoch(), epoch, "the epoch moved");

    let answer = queued.join().expect("the queued request answers");
    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "stale_authority",
        "{answer}: the gate's own word for a launch that moved past the request (R-M3-42)"
    );
    assert_eq!(
        gateway.slot_waiting(public),
        0,
        "the ended request left the line, so nothing stands in front of the launch that came"
    );
    pool.release(2);
    let _ = first.answer.join();
    let _ = second.answer.join();
}

/// R-9, I5 and R-M3-49: a routed switch's fence, taken while the ledger holds a **waiting**
/// request, never under-counts the endpoint. The fence advances no epoch and cancels nothing
/// (R-M3-24): the request the ledger is holding has its turn at the gate already — the claim
/// follows the turn — so the gate runs it, the fence's quietness test is of what the gate **runs**
/// (the line is drained too, bounded by the switch's own bound), and the hand-back opens the
/// endpoint the fence found — with the waiter still in the line, which the first request after it
/// proves.
#[test]
fn a_fence_taken_over_a_ledger_waiter_counts_the_waiter() {
    let (_host, admission, _clock, public, private, gateway) =
        slot_fixture(pool_row(2), Limits::DEFAULT);
    let pool = pool(private);
    let first = Client::reading(public, &stream("first"));
    let second = Client::reading(public, &stream("second"));
    let queued = ask(public, &stream("queued"));
    wait_until("the third request to queue at the ledger", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });

    let epoch = admission.epoch();
    let SwitchFence::Fenced(fence) = admission.reserve_switch(public, "beta", None, Duration::ZERO)
    else {
        panic!("a loaded endpoint with known activity fences at once");
    };
    assert_eq!(
        admission.admitted_requests(),
        3,
        "the fence found every request the ledger is holding: two running and the waiter"
    );
    // R-M3-49's clause, pinned (C2, fix7b m1): the third one is a **running** request of the gate,
    // not a queued ticket — the claim follows the turn — which is what makes the fence's drain
    // count it. `admitted_requests` is the sum of both and cannot tell them apart.
    assert_eq!(
        admission.snapshot()["running_requests"].as_u64(),
        Some(3),
        "a request waiting in the ledger counts as running in the gate"
    );
    assert_eq!(
        gateway.slot_running(public),
        2,
        "the two streams hold their places"
    );
    assert_eq!(
        gateway.slot_waiting(public),
        1,
        "the waiter holds its place in the line"
    );
    assert!(
        matches!(
            admission.switch_fenced_for(public, "beta"),
            SwitchFenced::Draining
        ),
        "quietness under the fence is what runs, and the gate runs the whole line: the streams and \
         the waiter are its work"
    );
    assert!(
        matches!(
            admission.reserve_manual_unload(),
            Err(crate::hibernation::ManualUnloadRejection::InferenceBusy)
        ),
        "and the gate refuses a teardown over the requests the ledger is holding"
    );

    // The attempt hands its fence back with nothing moved: the ledger's waiter is untouched, and
    // the slot that comes free is served to it.
    drop(fence);
    assert_eq!(
        admission.epoch(),
        epoch,
        "the fence advanced no epoch (R-M3-24)"
    );
    assert_eq!(
        gateway.slot_waiting(public),
        1,
        "the fence cancelled nothing (R-M3-24)"
    );
    pool.release(1);
    describe_dial(
        &pool,
        &gateway,
        public,
        3,
        "the freed slot dials the waiter the fence left standing",
    );
    pool.end(2);
    let answer = queued.join().expect("the queued request answers");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    pool.release(2);
    let _ = first.answer.join();
    let _ = second.answer.join();
}

/// I5, and the `Pinned` shape's own rule: a body the port cannot write a slot number into — here a
/// body that is not JSON at all, which this port forwards as it came — is `unrewritable`: the
/// engine gets the client's bytes, the port says so once in the log, and the request **is counted**
/// against the slot the ledger admitted it to. A body the port cannot rewrite is not a request the
/// ledger stops counting. The row is the **launch's** and not each request's (m5): a second body
/// of the same shape says nothing more, because the shape is the client's to repeat as often as it
/// likes and the log is not its place to fill.
#[test]
fn a_body_the_port_cannot_write_its_slot_into_is_counted() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let client = Client::bytes(
        public,
        &text_request("/v1/chat/completions", "not a JSON object"),
    );

    describe_dial(
        &pool,
        &gateway,
        public,
        1,
        "a body the port cannot rewrite is dialed all the same",
    );
    assert_eq!(
        pool.bodies(1)[0],
        "not a JSON object",
        "the engine gets the client's bytes: the port writes `id_slot` into a body it can read"
    );
    assert_eq!(
        gateway.slot_running(public),
        1,
        "and the ledger counts the request against the slot it admitted it to"
    );
    let events = recorded(&gateway, "gateway_request_routed");
    assert!(
        events
            .iter()
            .any(|event| event.contains("id_slot") && event.contains("as the client sent it")),
        "the log names the body it would not rewrite: {events:?}"
    );

    // m5: the row belongs to the launch, not to each request of it. A second body of the same
    // shape is dialed and counted all the same, and says nothing more: the shape is the client's
    // to repeat as often as it likes, and a warning per request is a log a client fills.
    let again = Client::bytes(
        public,
        &text_request("/v1/chat/completions", "not a JSON object"),
    );
    describe_dial(
        &pool,
        &gateway,
        public,
        2,
        "a second body of the shape the port cannot rewrite is dialed too",
    );
    let said: Vec<String> = recorded(&gateway, "gateway_request_routed")
        .into_iter()
        .filter(|event| event.contains("id_slot"))
        .collect();
    assert_eq!(
        said.len(),
        1,
        "the launch says its unrewritable shape once: {said:?}"
    );
    assert_eq!(
        gateway.slot_running(public),
        2,
        "and both requests are counted against their places"
    );
    pool.release(2);
    let _ = client.answer.join();
    let _ = again.answer.join();
}

/// R-M3-44, the `Count` shape: an engine that places its own requests (`pin: false`) is admitted by
/// number. A client's `id_slot` names the ledger **nothing** — it does not take that place, does
/// not queue behind the request that holds it, and does not hold the line for anyone else — and the
/// body is never rewritten, pin included.
#[test]
fn a_count_launch_ignores_a_clients_id_slot() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(count_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let pinned = Client::reading(public, &stream_pinned("mine", "1"));

    assert_eq!(
        gateway.slot_taken(public),
        vec![0],
        "the client's number names the ledger no place: it takes the first free one"
    );
    let next = Client::reading(public, &stream("lowest"));
    assert_eq!(
        gateway.slot_taken(public),
        vec![0, 1],
        "and it queues by count, so a second request runs beside it"
    );
    let bodies = pool.bodies(2);
    assert!(
        bodies.contains(&pinned_wire("mine", "1")),
        "the client's `id_slot` reaches the engine as its client wrote it: {bodies:?}"
    );
    assert!(
        bodies.contains(&plain_wire("lowest")),
        "and the port writes no number into the other body: {bodies:?}"
    );

    // The third request waits for a place of the count, and is served on one: no client's number
    // holds this line.
    let third = ask(public, &stream_pinned("third", "0"));
    wait_until("the third request to queue", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });
    assert_eq!(pool.accepted(), 2, "the count is full");
    pool.release(1);
    describe_dial(
        &pool,
        &gateway,
        public,
        3,
        "the freed place dials the third request",
    );
    pool.end(2);
    let answer = third.join().expect("the third request answered");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(
        pool.bodies(3)
            .iter()
            .any(|body| body == &pinned_wire("third", "0")),
        "the body the engine gets is the client's own: {:?}",
        pool.bodies(3)
    );
    pool.end(1);
    let _ = pinned.answer.join();
    let _ = next.answer.join();
}

/// R-M3-44, the `Emulated` shape: a pooled launch's slots are not places a client may name, so its
/// `id_slot` is ignored for the queueing as well, and no body is rewritten.
#[test]
fn an_emulated_pool_ignores_a_clients_id_slot() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pool_row(3), Limits::DEFAULT);
    let pool = pool(private);

    let named = Client::reading(public, &stream_pinned("mine", "2"));
    let other = Client::reading(public, &stream("other"));

    assert_eq!(
        gateway.slot_taken(public),
        vec![0, 1],
        "a client's number takes no numbered place of the quota: the lowest free places are used"
    );
    let bodies = pool.bodies(2);
    assert!(
        bodies.contains(&pinned_wire("mine", "2")),
        "the quota writes no slot into a body: {bodies:?}"
    );
    assert!(bodies.contains(&plain_wire("other")), "{bodies:?}");
    pool.release(2);
    let _ = named.answer.join();
    let _ = other.answer.join();
}

/// R-M3-44, the `Pinned` shape: `-1` and `null` are the client's word for "you choose". The ledger
/// takes the lowest free slot and writes its number into the body, exactly as for a request that
/// named no key at all.
#[test]
fn a_negative_or_null_id_slot_asks_the_port_to_choose() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let minus = Client::reading(public, &stream_pinned("minus", "-1"));
    assert_eq!(
        gateway.slot_taken(public),
        vec![0],
        "the port chose the lowest free place"
    );
    let null = Client::reading(public, &stream_pinned("null", "null"));
    assert_eq!(gateway.slot_taken(public), vec![0, 1]);
    let bodies = pool.bodies(2);
    assert!(
        bodies.contains(&wire("minus", 0)),
        "-1 asks the port to choose, and its number is written in: {bodies:?}"
    );
    assert!(
        bodies.contains(&wire("null", 1)),
        "a `null` asks the same, and takes the next free place: {bodies:?}"
    );
    pool.release(2);
    let _ = minus.answer.join();
    let _ = null.answer.join();
}

/// R-M3-44, the `Pinned` shape: a number the launch has no slot for, and a value that is not a
/// number at all, are **not** the client's word for "you choose". The port writes nothing, the
/// engine answers the request as it answers a name it does not serve, and the ledger counts the
/// request against a free place, so neither value holds the line.
#[test]
fn an_id_slot_the_launch_has_no_slot_for_is_left_to_the_engine() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let high = Client::reading(public, &stream_pinned("high", "5"));
    assert_eq!(
        pool.bodies(1)[0],
        pinned_wire("high", "5"),
        "the number the launch has no slot for reaches the engine as the client wrote it"
    );
    assert_eq!(
        gateway.slot_taken(public),
        vec![0],
        "and it is counted against a place, not pinned to a slot it has no claim on"
    );

    let text = Client::reading(public, &stream_pinned("text", r#""one""#));
    assert_eq!(
        pool.bodies(2)[1],
        pinned_wire("text", r#""one""#),
        "a value that is not a number is the engine's to answer, and the port rewrites nothing"
    );
    assert_eq!(gateway.slot_taken(public), vec![0, 1]);

    // A client's number out of the count never holds the line: both places are counted, the third
    // request waits, and it is served when a place comes free.
    let third = ask(public, &stream("third"));
    wait_until("the third request to queue", PATIENCE, || {
        gateway.slot_waiting(public) == 1
    });
    pool.release(1);
    describe_dial(
        &pool,
        &gateway,
        public,
        3,
        "the freed place dials the third request",
    );
    pool.end(2);
    let answer = third.join().expect("the third request answered");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    // Every stream the pool took is ended by the test that reads its answer (I-C): the join of a
    // client of a stream nobody ends waits for the pool's own deadline, and the test would pass on
    // that 30 s instead of on the ledger.
    pool.end(1);
    let _ = high.answer.join();
    let _ = text.answer.join();
}

/// R-M3-44, exactly: `-1` is the client's word for "you choose"; **every other negative** is a
/// number the launch has no slot for. It names no pin, the port writes nothing into the body, and
/// the engine is the one that answers the name it does not serve.
#[test]
fn a_negative_id_slot_that_is_not_minus_one_is_left_to_the_engine() {
    let (_host, _admission, _clock, public, private, gateway) =
        slot_fixture(pinned_row(2), Limits::DEFAULT);
    let pool = pool(private);

    let below = Client::reading(public, &stream_pinned("below", "-2"));

    assert_eq!(
        pool.bodies(1)[0],
        pinned_wire("below", "-2"),
        "the body reaches the engine as its client wrote it: no number is spliced into a negative \
         the launch has no slot for"
    );
    assert_eq!(
        gateway.slot_taken(public),
        vec![0],
        "and it is counted against a free place, not pinned to a slot of a name it does not have"
    );
    pool.end(0);
    let _ = below.answer.join();
}

// ---- the second fix round of Task 7 (R-M3-49, I-B, I-C) -------------------------------------

/// R-M3-49 (I-A): the ledger's place is taken **after** the request has its gate turn, not
/// between the admission and it. Under the serial native-cache rule that is what keeps the two
/// FIFOs in one order: the gate holds a request at its queue and the ledger takes **no** place for
/// a request it has not started. Two requests arriving one after the other at a launch with one
/// stated slot are therefore both served, and the second's wait is the gate's, paced at the poll —
/// the test's own bound, so an inversion fails it in a second.
///
/// The name says what this proves, and it is not the deadlock (C2, fix7b m3): `Client::reading`
/// waits for the first chunk before the second request is sent, so nothing ever enters the ledger
/// out of gate order and the inversion's window is not reproduced here. What fails when the order
/// moves back is this one: a request the gate has not started takes no place in the ledger's line.
#[test]
fn under_the_serial_rule_a_request_the_gate_has_not_started_takes_no_ledger_place() {
    let limits = Limits {
        poll_interval: Duration::from_millis(5),
        // The bound a deadlocked pair would hit: the test fails on its own deadline, not on the
        // 1800 s of the queue.
        queue_timeout: Duration::from_secs(1),
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, gateway) = slot_fixture(count_row(1), limits);
    let mut target = admission
        .target()
        .expect("the fixture launch is remembered");
    target.restore_mode = crate::hibernation::RestoreMode::NativeCache;
    admission.retarget(target);
    let pool = pool(private);

    let first = Client::reading(public, &stream("first"));
    let second = ask(public, &stream("second"));

    // The gate runs one request at a time, so the second stands in the gate's queue. The ledger
    // numbers no place for it there: its line is the first request's place and nothing else.
    describe_dial(
        &pool,
        &gateway,
        public,
        1,
        "the gate's first request is at the model",
    );
    wait_until("the gate to hold the second request", PATIENCE, || {
        admitted(&admission) == 2
    });
    assert_eq!(
        gateway.slot_running(public),
        1,
        "the launch's one place is the running request's"
    );
    assert_eq!(
        gateway.slot_waiting(public),
        0,
        "a request the gate has not started takes no place in the ledger's line"
    );
    assert_eq!(
        pool.accepted(),
        1,
        "and it dials no backend it has not been given its turn for"
    );

    // The first stream's upstream EOF gives back its place and its turn: the second request is
    // started by the gate, enters the ledger, and is served.
    pool.end(0);
    let _ = first.answer.join();
    describe_dial(
        &pool,
        &gateway,
        public,
        2,
        "the gate's turn and the freed place serve the second request",
    );
    pool.end(1);
    let answer = second.join().expect("the second request answered");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(
        !answer.contains("504"),
        "{answer}: no queue timeout on a serial pair"
    );
    wait_until("the ledger to empty", PATIENCE, || {
        gateway.slot_running(public) == 0 && gateway.slot_waiting(public) == 0
    });
}
