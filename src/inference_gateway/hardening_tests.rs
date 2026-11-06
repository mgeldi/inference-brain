//! What the gateway does about a client that is slow, stalled, gone or too many: the deadline for
//! a request head, the deadlines and the size limit for a body, the cap on connections, and the
//! one JSON shape of every refusal the gateway makes itself, including the ones hyper makes for
//! it. `failure_tests` has the rest of what the other side can do wrong.
//!
//! A deadline cannot be waited out at its real length, so a test lowers the one it is about for
//! its own gateway (`Limits`) and waits for the effect, with `PATIENCE` as the ceiling that only a
//! broken gateway reaches. A test that needs a first request to succeed under a lowered deadline
//! runs its scenario again when the deadline passed before the client got to act, which a loaded
//! machine can make happen.

use super::accept_tests::recorded;
use super::core_tests::{host_fixture_with, make_sleeping, read_request};
use super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, connect, get, post_json,
    post_with_length, read_until_closed, scripted_backend, unserved_backend, wait_for_release,
};
use super::limits::Limits;
use super::notices::Notices;
use super::routing_tests::routable_view;
use super::{Accept, GatewayPorts, accept_loop, private_port};
use crate::hibernation::{BlockReason, Phase};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventLog, EventSeverity};
use crate::testkit::{PATIENCE, wait_for, wait_until};
use crate::units::Port;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::IpAddr;
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const QUICK: Duration = Duration::from_millis(100);

/// How long a test waits for a connection to be closed by a lowered head deadline. hyper has a head
/// deadline of its own, 30 s, which a gateway that never applied the lowered one would still meet:
/// a test that waited that long would pass for the wrong deadline. So these tests give up at half
/// of the `PATIENCE` that equals it, which only a gateway that is not applying its own deadline
/// reaches. It is derived, and a ceiling: a gateway that works closes at once.
const SOONER_THAN_HYPER_DEFAULT: Duration = Duration::from_secs(PATIENCE.as_secs() / 2);

/// A head deadline that a request in flight has to outlast several times.
const HEAD_WINDOW: Duration = Duration::from_millis(400);

fn quick_heads() -> Limits {
    Limits {
        head_timeout: QUICK,
        ..Limits::DEFAULT
    }
}

/// One whole answer of the gateway on a connection that stays open: its head and the body that
/// `Content-Length` counts. `None` when the connection ended first.
fn read_answer(client: &mut TcpStream) -> Option<String> {
    let mut reader = BufReader::new(client);
    let mut answer = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        answer.push_str(&line);
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().ok()?;
        }
        if line == "\r\n" {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    answer.push_str(&String::from_utf8_lossy(&body));
    Some(answer)
}

/// The value of the header `name` in the head of `response`.
pub(super) fn header_of(response: &str, name: &str) -> Option<String> {
    let head = response
        .split_once("\r\n\r\n")
        .map_or(response, |(head, _)| head);
    head.lines().skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}

// ---- the head

#[test]
fn a_client_that_stops_in_the_middle_of_a_head_is_dropped_when_the_head_deadline_passes() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(quick_heads());
    let backend = unserved_backend(private);
    let mut client = connect(public);
    client
        .set_read_timeout(Some(SOONER_THAN_HYPER_DEFAULT))
        .unwrap();
    client
        .write_all(b"POST /completion HTTP/1.1\r\nHost: fixt")
        .unwrap();
    let mut received = Vec::new();

    // The client sends nothing more. Only the gateway ending the connection ends this read.
    read_until_closed(&mut client, &mut received);

    assert_eq!(String::from_utf8_lossy(&received), "");
    assert_eq!(admitted(&admission), 0);
    assert_untouched(&backend);
}

/// Sends one request on a connection that stays open and reports whether the gateway answered it
/// and then closed the connection by itself once the head deadline had passed. `false` when the
/// deadline passed before the request was sent or answered.
fn answered_once_then_closed(public: Port) -> bool {
    let mut client = connect(public);
    // best effort: a connection that is already closed fails the read below, which says so
    let _ = client.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    let Some(answer) = read_answer(&mut client) else {
        return false;
    };
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    client
        .set_read_timeout(Some(SOONER_THAN_HYPER_DEFAULT))
        .unwrap();
    let mut after = Vec::new();
    read_until_closed(&mut client, &mut after);
    assert!(after.is_empty(), "{}", String::from_utf8_lossy(&after));
    true
}

#[test]
fn an_idle_connection_is_closed_when_the_head_deadline_passes_after_its_last_request() {
    let limits = Limits {
        head_timeout: Duration::from_millis(250),
        ..Limits::DEFAULT
    };
    let (_host, admission, clock, public, _private, _gateway) = host_fixture_with(limits);
    // The gateway answers `/health` itself while the model sleeps: no backend is needed.
    make_sleeping(&admission, &clock);

    wait_until(
        "a request to be answered and its idle connection closed",
        PATIENCE,
        || answered_once_then_closed(public),
    );
}

/// The deadline for a head is for a client that is still sending one. A request that has been
/// received and is waiting for its answer, as every request does during a long prefill, has none.
#[test]
fn a_request_waiting_for_its_answer_is_not_cut_off_by_the_head_deadline() {
    // A deadline long enough for a loaded machine to send one request in, so that the deadline is
    // not what ends the scenario before it starts.
    let limits = Limits {
        head_timeout: HEAD_WINDOW,
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(limits);
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let backend = scripted_backend(private, move |mut stream| {
        let _ = read_request(&mut stream);
        seen_tx.send(()).unwrap();
        released.recv_timeout(PATIENCE).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    let mut client = post_with_length(public, 2, b"{}");
    seen.recv_timeout(PATIENCE).unwrap();

    // negative assertion: bounded observation window. Several head deadlines pass while the
    // backend works on the request.
    std::thread::sleep(HEAD_WINDOW * 3);
    assert_eq!(admitted(&admission), 1);
    release.send(()).unwrap();
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);

    let response = String::from_utf8_lossy(&received);
    assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
    assert!(response.ends_with("ok"), "{response}");
    backend.join().unwrap();
    wait_for_release(&admission, "the answered request to release admission");
}

// ---- the body

#[test]
fn a_client_that_stops_sending_a_body_gets_a_408_and_never_a_slot() {
    let limits = Limits {
        body_idle_timeout: QUICK,
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(limits);
    let backend = unserved_backend(private);
    // The head promises 100 body bytes; ten arrive and the client goes quiet.
    let mut client = post_with_length(public, 100, b"0123456789");
    let mut received = Vec::new();

    read_until_closed(&mut client, &mut received);

    assert_gateway_error(
        &String::from_utf8_lossy(&received),
        408,
        "request body upload timed out",
    );
    assert_eq!(admitted(&admission), 0);
    assert_untouched(&backend);
}

#[test]
fn a_body_that_trickles_is_cut_off_by_the_deadline_for_all_of_it() {
    let limits = Limits {
        body_timeout: Duration::from_millis(250),
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(limits);
    let backend = unserved_backend(private);
    let mut client = post_with_length(public, 1_000_000, b"");
    client.set_nonblocking(true).unwrap();
    let mut received = Vec::new();

    // A byte at each poll never leaves a pause long enough to be a stall, and never finishes.
    // The wait ends when the gateway has answered and closed the connection.
    wait_until("the deadline to end the upload", PATIENCE, || {
        // best effort: once the gateway has answered it may close, and the byte goes nowhere
        let _ = client.write(b"x");
        let mut chunk = [0u8; 1024];
        match client.read(&mut chunk) {
            Ok(0) => true,
            Ok(count) => {
                received.extend_from_slice(&chunk[..count]);
                false
            }
            Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
        }
    });

    assert_gateway_error(
        &String::from_utf8_lossy(&received),
        408,
        "request body upload timed out",
    );
    assert_eq!(admitted(&admission), 0);
    assert_untouched(&backend);
}

#[test]
fn a_client_that_leaves_mid_upload_is_a_disconnect_and_not_a_413() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture_with(Limits::DEFAULT);
    let backend = unserved_backend(private);
    let mut client = post_with_length(public, 100, b"0123456789");
    // The client ends its sending side and keeps listening, so an answer, whichever, would arrive.
    client.shutdown(Shutdown::Write).unwrap();
    let mut received = Vec::new();

    read_until_closed(&mut client, &mut received);

    assert_eq!(
        String::from_utf8_lossy(&received),
        "",
        "no answer to a client that left"
    );
    let logged = wait_for("the disconnect to be logged", PATIENCE, || {
        let logged = recorded(&gateway, "gateway_client_disconnected");
        (!logged.is_empty()).then_some(logged)
    });
    assert!(
        logged[0].contains("closed its connection during an upload"),
        "{logged:?}"
    );
    assert_eq!(admitted(&admission), 0);
    assert_untouched(&backend);
}

/// A request that admission is certain to turn away is answered from its head, whatever its body
/// is doing: reading it first would buy nothing and hold memory in the state where nobody is
/// served.
#[test]
fn a_request_that_is_certain_to_be_refused_is_refused_before_its_body_is_read() {
    for (name, phase, reason, message) in [
        (
            "stopped",
            Phase::Stopped,
            BlockReason::ManuallyUnloaded,
            "manually unloaded",
        ),
        (
            "leased",
            Phase::Leased,
            BlockReason::GpuLeaseActive,
            "GPU lease is active",
        ),
    ] {
        let (_host, admission, _clock, public, private, gateway) =
            host_fixture_with(Limits::DEFAULT);
        let backend = unserved_backend(private);
        admission.block(phase, reason, false);
        // The head promises 1000 bytes, ten arrive, and the client goes quiet.
        let mut client = post_with_length(public, 1000, b"0123456789");
        let mut received = Vec::new();

        read_until_closed(&mut client, &mut received);

        let response = String::from_utf8_lossy(&received);
        assert_gateway_error(&response, 503, message);
        assert_eq!(admission.snapshot()["queued_requests"], 0, "{name}");
        assert_eq!(gateway.body_bytes_held(), 0, "{name}");
        assert_untouched(&backend);
    }
}

// ---- the memory the bodies hold

/// A gateway that may hold 100 bytes of request bodies, 64 for one of them.
fn small_budget() -> Limits {
    Limits {
        body_bytes: 64,
        body_budget: 100,
        ..Limits::DEFAULT
    }
}

/// Reads whatever the gateway has sent so far on `client`, without waiting for more. `None` when
/// there is nothing yet; an empty vector when the connection has ended.
fn answer_so_far(client: &mut TcpStream) -> Option<Vec<u8>> {
    client.set_nonblocking(true).unwrap();
    let mut received = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match client.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                return (!received.is_empty()).then_some(received);
            }
            Err(_) => break,
        }
    }
    Some(received)
}

/// Waits until `count` of `clients` have been answered, and returns the answers; the clients that
/// have not been are left in `clients`.
fn turned_away(clients: &mut Vec<TcpStream>, count: usize) -> Vec<String> {
    let mut answers = Vec::new();
    wait_until("the uploads to be turned away", PATIENCE, || {
        let mut index = 0;
        while index < clients.len() {
            match answer_so_far(&mut clients[index]) {
                Some(answer) => answers.push(String::from_utf8_lossy(&answer).into_owned()),
                None => {
                    index += 1;
                    continue;
                }
            }
            drop(clients.remove(index));
        }
        answers.len() >= count
    });
    answers
}

/// Accepts what a door gives as clients that come from `peer`, whatever they really are.
struct AsPeer {
    listener: tokio::net::TcpListener,
    peer: std::net::SocketAddr,
}
impl Accept for AsPeer {
    async fn accept(&mut self) -> io::Result<(tokio::net::TcpStream, std::net::SocketAddr)> {
        let (stream, _) = self.listener.accept().await?;
        Ok((stream, self.peer))
    }
}

/// A second door into `gateway`, on a port of its own, through which every client appears to come
/// from `peer`: the tests run on this machine, whose clients are held to no share.
fn door_for(gateway: &GatewayPorts, public: Port, peer: IpAddr) -> Port {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = Port::from(listener.local_addr().unwrap().port());
    let _entered = gateway.runtime.enter();
    let door = AsPeer {
        listener: tokio::net::TcpListener::from_std(listener).unwrap(),
        peer: std::net::SocketAddr::new(peer, 40_000),
    };
    let env = gateway.accept_env(public, private_port(public).unwrap(), "127.0.0.1");
    gateway.runtime.spawn(accept_loop(door, env));
    port
}

#[test]
fn one_remote_address_cannot_hold_the_whole_body_budget() {
    // Of a budget of 1000, an address may hold 100.
    let limits = Limits {
        body_bytes: 64,
        body_budget: 1000,
        body_peer_budget: 100,
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, gateway) = host_fixture_with(limits);
    let backend = unserved_backend(private);
    let (greedy, other) = (IpAddr::from([10, 0, 0, 7]), IpAddr::from([10, 0, 0, 8]));
    let (greedy_door, other_door) = (
        door_for(&gateway, public, greedy),
        door_for(&gateway, public, other),
    );

    // One address promises 40 bytes four times, and sends none. Two fit its share; the whole
    // budget, 1000, has room for all four, and the other two are told at once.
    let mut clients: Vec<TcpStream> = (0..4)
        .map(|_| post_with_length(greedy_door, 40, b""))
        .collect();
    let refused = turned_away(&mut clients, 2);

    assert_eq!(clients.len(), 2);
    for answer in &refused {
        assert_gateway_error(
            answer,
            503,
            "this address is holding as many request bodies as it may",
        );
        assert_eq!(header_of(answer, "retry-after").as_deref(), Some("1"));
    }
    assert_eq!(gateway.budget.held_by(greedy), 80);
    assert_eq!(gateway.body_bytes_held(), 80);
    let logged = recorded(&gateway, "gateway_body_budget_full");
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].contains("for one address"), "{logged:?}");

    // Another address has a share of its own, and so have the clients of this machine, which
    // have none: four bodies of 64 are more than a share, and nobody turns them away.
    let mut others = [post_with_length(other_door, 40, b"")];
    let mut local: Vec<TcpStream> = (0..4).map(|_| post_with_length(public, 64, b"")).collect();
    wait_until("their bodies to be reserved", PATIENCE, || {
        gateway.budget.held_by(other) == 40 && gateway.body_bytes_held() == 80 + 40 + 4 * 64
    });
    for client in others.iter_mut().chain(local.iter_mut()) {
        assert_eq!(
            answer_so_far(client),
            None,
            "an upload that fits is not turned away"
        );
    }

    // The greedy address gets its share back when its uploads end.
    drop(clients);
    wait_until("the share to come back", PATIENCE, || {
        gateway.budget.held_by(greedy) == 0
    });
    let mut again = post_with_length(greedy_door, 40, b"");
    wait_until("the next upload to be reserved", PATIENCE, || {
        gateway.budget.held_by(greedy) == 40
    });
    assert_eq!(answer_so_far(&mut again), None);
    assert_eq!(admitted(&admission), 0);
    assert_untouched(&backend);
}

#[test]
fn uploads_that_pass_the_budget_between_them_are_refused_before_their_bodies_are_read() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture_with(small_budget());
    let backend = unserved_backend(private);
    // Eight clients each promise 40 bytes of a budget of 100, send the head and nothing else.
    let mut clients: Vec<TcpStream> = (0..8).map(|_| post_with_length(public, 40, b"")).collect();

    // Two of them fit. The other six are told at once, with the bytes of their bodies unsent.
    let refused = turned_away(&mut clients, 6);

    // The two that are left are the ones that fit, and wait for the rest of their bodies.
    let waiting = clients;
    assert_eq!(waiting.len(), 2);
    for answer in &refused {
        assert_gateway_error(
            answer,
            503,
            "the gateway is holding as many request bodies as it may",
        );
        assert_eq!(header_of(answer, "retry-after").as_deref(), Some("1"));
    }
    // What is held is what the two reserved, whatever the six asked for.
    assert_eq!(gateway.body_bytes_held(), 80);
    assert_eq!(admitted(&admission), 0);
    assert_untouched(&backend);
    let logged = recorded(&gateway, "gateway_body_budget_full");
    assert_eq!(logged.len(), 1, "{logged:?}");

    // Their places come back when they go, and the next upload fits.
    drop(waiting);
    wait_until("the uploads to give their places back", PATIENCE, || {
        gateway.body_bytes_held() == 0
    });
    let mut again = post_with_length(public, 40, b"");
    assert_eq!(
        answer_so_far(&mut again),
        None,
        "an upload that fits is not turned away"
    );
}

/// A request waits in the queue with its body, and the body is memory for all that time.
#[test]
fn a_request_in_the_queue_keeps_its_place_in_the_budget() {
    // Room for the bodies, the counted peaks of their parses and the host's own copies of the
    // bytes it holds (R-M3-52): this test is about the queue, and every request that reaches it
    // has been paid for.
    let limits = Limits {
        body_bytes: 64,
        body_budget: 16 * 1024,
        body_peer_budget: 16 * 1024,
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, gateway) = host_fixture_with(limits);
    let mut target = admission.target().unwrap();
    target.restore_mode = crate::hibernation::RestoreMode::NativeCache;
    admission.retarget(target);
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let listener =
        std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let backend = std::thread::spawn(move || {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
        for turn in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(PATIENCE)).unwrap();
            let _ = read_request(&mut stream);
            if turn == 0 {
                seen_tx.send(()).unwrap();
                released.recv_timeout(PATIENCE).unwrap();
            }
            stream.write_all(ok).unwrap();
        }
    });

    // The first request is on the backend. The second, with a body of 40 bytes, is behind it:
    // the model serves one request at a time.
    let mut first = post_with_length(public, 2, b"{}");
    seen.recv_timeout(PATIENCE).unwrap();
    let mut second = post_with_length(public, 40, &[b'x'; 40]);
    wait_until("the second request to be queued", PATIENCE, || {
        admission.snapshot()["queued_requests"] == 1
    });

    // Received and waiting, its 40 bytes are still held.
    assert!(gateway.body_bytes_held() >= 40);
    release.send(()).unwrap();
    let (mut one, mut two) = (Vec::new(), Vec::new());
    read_until_closed(&mut first, &mut one);
    read_until_closed(&mut second, &mut two);
    assert!(String::from_utf8_lossy(&one).starts_with("HTTP/1.1 200 "));
    assert!(String::from_utf8_lossy(&two).starts_with("HTTP/1.1 200 "));
    backend.join().unwrap();
    wait_until("the bodies to give their places back", PATIENCE, || {
        gateway.body_bytes_held() == 0
    });
}

/// The bytes a splice's copy costs are held by a guard the request owns, taken on the async side
/// before a byte of the copy exists, and the guard travels with the copy. A client that ends its
/// connection while the route is in flight drops the request at its `.await`, and that drop gives
/// back the charge and the address's share of it. A gateway whose route charged with a raw `take`,
/// on a thread the request does not own, keeps those bytes for the life of the process, and every
/// later body from that address is the 503 of a full buffer.
///
/// The copy is stood still by the budget's own gate (`park_the_copy`), charged and not yet
/// allocated: the test *proves* the charge stands before the client goes, and does not race an
/// allocator for the moment the walk-away has to land in.
#[test]
fn the_splice_charge_and_the_peer_share_go_back_when_the_client_walks_away_mid_route() {
    let body = format!(
        r#"{{"model":"quick","prompt":"{}"}}"#,
        "x".repeat(64 * 1024)
    );
    // The charge the copy pays: the body it copies and the JSON text of the id written into it.
    let cost = body.len() + r#""served-alpha""#.len();
    let peak = body.len() + cost;
    let limits = Limits {
        body_budget: peak + 1024,
        body_peer_budget: peak + 1024,
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, gateway) = host_fixture_with(limits);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    // The backend port is held by this listener: the walked-away request has nothing to dial.
    let _backend = unserved_backend(private);
    let peer = IpAddr::from([10, 0, 0, 9]);
    let door = door_for(&gateway, public, peer);
    let release = gateway.budget.park_the_copy();

    let client = post_with_length(door, body.len(), body.as_bytes());
    // The copy stands at the gate: the body is held, and the copy it is about to make is charged
    // on top of it. With the copy parked, this state does not move until the test lets it.
    crate::testkit::wait_for_describing("the copy's charge to be taken", PATIENCE, || {
        let held = gateway.body_bytes_held();
        (held >= peak).then_some(()).ok_or(format!(
            "{} held, {} by the peer",
            held,
            gateway.budget.held_by(peer)
        ))
    });

    // The client is gone: the connection ends, no answer is read, and hyper drops the request at
    // its `.await`, the guard it owned with it.
    client.shutdown(Shutdown::Write).unwrap();
    drop(client);

    // The copy is let go: it allocates, answers, and its bytes are handed to no living request.
    release
        .send(())
        .expect("the parked copy is standing at the gate");
    // Nothing of it is kept: the whole of the charge, and the share of the address that sent the
    // body, are back.
    crate::testkit::wait_for_describing(
        "the splice charge and the peer share to come back",
        PATIENCE,
        || {
            let held = (gateway.body_bytes_held(), gateway.budget.held_by(peer));
            (held == (0, 0))
                .then_some(())
                .ok_or(format!("{} held, {} by the peer", held.0, held.1))
        },
    );
}

// ---- the connections

#[test]
fn a_connection_over_the_cap_is_answered_503_and_closed_and_the_others_are_not_touched() {
    let limits = Limits {
        connections: 3,
        ..Limits::DEFAULT
    };
    let (_host, admission, clock, public, _private, gateway) = host_fixture_with(limits);
    make_sleeping(&admission, &clock);
    let mut held: Vec<TcpStream> = (0..3).map(|_| connect(public)).collect();
    wait_until("the three connections to be served", PATIENCE, || {
        gateway.connection_count() == 3
    });

    let refused = get(public, "/health");

    assert_gateway_error(
        &refused,
        503,
        "too many open connections to the inference endpoint",
    );
    assert_eq!(header_of(&refused, "retry-after").as_deref(), Some("1"));
    let logged = recorded(&gateway, "gateway_connection_refused");
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].contains("may have 3 open"), "{logged:?}");
    // The connections inside the cap carry on as they were.
    let first = &mut held[0];
    first
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let answer = read_answer(first).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");

    // A place that frees is taken by the next client.
    drop(held.remove(1));
    wait_until("a place to be free again", PATIENCE, || {
        get(public, "/health").starts_with("HTTP/1.1 200 ")
    });
    // The refusals were one event: a kind of notice is let through once per interval.
    assert_eq!(recorded(&gateway, "gateway_connection_refused").len(), 1);
}

#[test]
fn an_address_over_its_share_is_answered_503_while_the_rest_of_the_cap_stays_free() {
    // Every client of a test is the loopback address; its share is lowered to two.
    let limits = Limits {
        loopback_connections: 2,
        ..Limits::DEFAULT
    };
    let (_host, admission, clock, public, _private, gateway) = host_fixture_with(limits);
    make_sleeping(&admission, &clock);
    let mut held: Vec<TcpStream> = (0..2).map(|_| connect(public)).collect();
    wait_until("the two connections to be served", PATIENCE, || {
        gateway.connection_count() == 2
    });

    let refused = get(public, "/health");

    assert_gateway_error(&refused, 503, "too many open connections from this address");
    assert_eq!(header_of(&refused, "retry-after").as_deref(), Some("1"));
    let logged = recorded(&gateway, "gateway_connection_refused");
    assert!(
        logged[0].contains("may have 2 open from its address"),
        "{logged:?}"
    );
    // The connections it holds carry on, and one that frees is taken by the address again.
    let first = &mut held[0];
    first
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    assert!(read_answer(first).unwrap().starts_with("HTTP/1.1 200 "));
    drop(held.remove(1));
    wait_until("the address to have a place again", PATIENCE, || {
        get(public, "/health").starts_with("HTTP/1.1 200 ")
    });
}

#[test]
fn a_kind_of_notice_is_recorded_once_per_interval() {
    let events = Arc::new(Mutex::new(EventLog::new(10)));
    let notices = Notices::new(Arc::clone(&events));

    for _ in 0..3 {
        notices.report(
            EventKind::GatewayConnectionRefused,
            EventSeverity::Warn,
            "again".into(),
        );
    }
    notices.report(
        EventKind::GatewayClientDisconnected,
        EventSeverity::Info,
        "gone".into(),
    );

    let log: serde_json::Value = serde_json::from_str(&events.lock_recover().json()).unwrap();
    let kinds: Vec<&str> = log["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["gateway_connection_refused", "gateway_client_disconnected"]
    );
}

// ---- the answer

/// The bytes the backend of the stalled-reader test answers with, far more than the buffers on the
/// way to a client can hold.
const BIG_ANSWER: usize = 48 * 1024 * 1024;

#[test]
fn a_client_that_stops_reading_is_dropped_and_the_model_is_released() {
    let limits = Limits {
        response_stall_timeout: QUICK,
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(limits);
    let (written_tx, written) = std::sync::mpsc::channel();
    let backend = scripted_backend(private, move |mut stream| {
        let _ = read_request(&mut stream);
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {BIG_ANSWER}\r\n\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..BIG_ANSWER / chunk.len() {
            stream.write_all(&chunk).unwrap();
        }
        written_tx.send(()).unwrap();
    });
    // A request of a few bytes, and a client that then reads nothing.
    let mut client = post_with_length(public, 2, b"{}");

    // The backend can write all of its answer: the gateway took it and threw it away once the
    // client had been given up, instead of leaving the backend blocked on a client that never reads.
    written.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    wait_for_release(&admission, "the abandoned answer to release the model");

    // The client, reading at last, finds a cut-off answer and a closed connection.
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);
    assert!(received.len() < BIG_ANSWER, "{} bytes", received.len());
}

// ---- the shape of what the gateway says

#[test]
fn a_parse_error_on_a_connection_that_was_in_use_gets_the_json_error_too() {
    let (_host, admission, clock, public, _private, _gateway) = host_fixture_with(Limits::DEFAULT);
    make_sleeping(&admission, &clock);
    let mut client = connect(public);
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let first = read_answer(&mut client).unwrap();
    assert!(first.starts_with("HTTP/1.1 200 "), "{first}");

    // The next request on the same connection is not a request.
    client.write_all(b"NOT A REQUEST\r\n\r\n").unwrap();
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);

    assert_gateway_error(
        &String::from_utf8_lossy(&received),
        400,
        "the request could not be parsed",
    );
}

#[test]
fn a_target_that_is_too_long_gets_the_json_error() {
    let (_host, _admission, _clock, public, _private, _gateway) =
        host_fixture_with(Limits::DEFAULT);

    let response = get(public, &format!("/{}", "a".repeat(70_000)));

    assert_gateway_error(&response, 414, "the request target is too long");
}

#[test]
fn an_empty_answer_of_the_backend_is_not_mistaken_for_one_of_hyper() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(Limits::DEFAULT);
    let backend = scripted_backend(private, |mut stream| {
        let _ = read_request(&mut stream);
        // No header but the length: once the gateway adds `connection: close` for a client that
        // asked for it, the answer is byte for byte what hyper writes for a request it cannot read.
        stream
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });

    // `post_json` asks for `Connection: close`.
    let response = post_json(public, "/completion");

    assert!(
        response.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "{response}"
    );
    assert!(
        response.ends_with("\r\n\r\n"),
        "an empty body stays empty: {response}"
    );
    assert!(
        !response.to_ascii_lowercase().contains("application/json"),
        "{response}"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the answered request to release admission");
}

#[test]
fn a_refusal_while_a_gpu_lease_is_active_says_when_to_ask_again() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(Limits::DEFAULT);
    let backend = unserved_backend(private);
    admission.block(Phase::Leased, BlockReason::GpuLeaseActive, false);

    let inference = post_json(public, "/completion");
    let slots = post_json(public, "/slots/0?action=save");
    let discovery = get(public, "/props");

    assert_gateway_error(&inference, 503, "GPU lease is active");
    assert_gateway_error(
        &slots,
        503,
        "native slot mutation requires an already loaded backend",
    );
    let body = body_of(&discovery);
    // The lease is the word a client acts on (BC-04): the inference route, the slot mutation that
    // needs a loaded backend, and the read the gateway answers itself all name it.
    assert_eq!(body_of(&inference)["error"]["code"], "gpu_lease_active");
    assert_eq!(
        body_of(&slots)["error"]["code"],
        "slot_mutation_needs_loaded",
        "{slots}"
    );
    assert_eq!(body["error"]["code"], "gpu_lease_active");
    assert_eq!(body["error"]["message"], "the model is not loaded (leased)");
    assert_eq!(body["status"], "unavailable");
    assert_eq!(body["ready"], false);
    assert_eq!(body["hibernation"]["state"], "leased");
    for response in [&inference, &slots, &discovery] {
        assert_eq!(
            header_of(response, "retry-after").as_deref(),
            Some("30"),
            "{response}"
        );
    }
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

#[test]
fn a_refusal_after_a_stop_does_not_promise_that_asking_again_helps() {
    let (_host, admission, _clock, public, _private, _gateway) = host_fixture_with(Limits::DEFAULT);
    admission.block(Phase::Stopped, BlockReason::ManuallyUnloaded, false);

    let inference = post_json(public, "/completion");
    let discovery = get(public, "/props");

    assert_gateway_error(&inference, 503, "manually unloaded");
    assert_gateway_error(&discovery, 503, "the model is not loaded (stopped)");
    for response in [&inference, &discovery] {
        assert_eq!(header_of(response, "retry-after"), None, "{response}");
    }
}
