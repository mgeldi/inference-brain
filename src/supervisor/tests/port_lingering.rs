//! The port of an engine behind the gateway is settled after the old model has stopped: a first
//! choice that only lingers is passed over, one something answers on is refused as it always was,
//! and the gateway, the status and a wake follow the port the launch settled.
//!
//! The kernel facts: a stopped engine leaves its connections lingering on its port for about a
//! minute, and Linux lets a bind pass them only when the binder carries the reuse flag of the
//! listener that left them. Upstream NInfer listens with `SO_REUSEPORT` only, which the standard
//! library's bind (`SO_REUSEADDR`) could not pass, so the next launch used to be refused. Part one
//! stands on `testkit::linger::linger_on` and tests the pieces; part two runs a supervisor behind a
//! real gateway against a fake engine that listens with `SO_REUSEPORT` only and closes every
//! connection first, as the engine did. Every test that moves a port claims a block of ports of its
//! own (`testkit::claim_gateway_block`): the window after a first choice is walked over ports that
//! only a claimed slice keeps out of other tests' hands.

use super::super::backend_port::{
    Patience, Standing, WINDOW, first_free_after, pass_over, refuse_answered_within, standing,
    wait_for_first_choice,
};
use super::snapshot_refusal::wait_loaded;
use super::*;
use crate::hibernation::Phase;
use crate::hibernation_policy::HibernationPolicy;
use crate::inference_gateway::{private_port, public_port_of};
use crate::testkit::linger::{Reuse, linger_on};
use crate::testkit::{GatewayBlock, claim_gateway_block, reserve_port, skip};
use std::io::ErrorKind;
use std::sync::mpsc;
use tokio::net::TcpSocket;

const SHORT: Duration = Duration::from_millis(150);

fn short() -> Patience {
    Patience {
        lingering: SHORT,
        answered: SHORT,
    }
}

fn in_use() -> std::io::Error {
    std::io::Error::from(ErrorKind::AddrInUse)
}

fn lingering_port(reuse: Reuse) -> Port {
    let port = Port::from(reserve_port());
    linger_on(port, reuse).unwrap();
    port
}

/// A claimed block for the window to walk over: the first backend port and the 31 after it, and
/// the public ports they are derived from. `None` after the reason has been said when this host
/// has no claim directory for the port pool.
fn claimed_block() -> Option<GatewayBlock> {
    let block = claim_gateway_block(WINDOW + 1);
    if block.is_none() {
        skip("this host has no usable claim directory for the port pool");
    }
    block
}

mod the_pieces {
    use super::*;

    #[test]
    fn a_port_is_free_lingering_or_answered() {
        let free = Port::from(reserve_port());
        assert!(matches!(standing(free), Ok(Standing::Free)));

        let lingering = lingering_port(Reuse::Unflagged);
        assert!(matches!(standing(lingering), Ok(Standing::Lingering(_))));

        let answered = Port::from(reserve_port());
        let _holder = TcpListener::bind(("127.0.0.1", answered.get())).unwrap();
        assert!(matches!(standing(answered), Ok(Standing::Answered(_))));
    }

    #[test]
    fn a_port_the_user_may_not_bind_is_an_error_and_not_a_lingering_port() {
        // Port 1 needs privileges an ordinary account lacks; a host that lets it bind has nothing
        // to say here.
        match standing(Port::from(1)) {
            Err(error) => assert_eq!(error.kind(), ErrorKind::PermissionDenied),
            Ok(_) => skip("this account may bind port 1"),
        }
    }

    /// What the owner met: NInfer listens with `SO_REUSEPORT` only, so the standard library's bind
    /// (`SO_REUSEADDR`) was refused while the engine could have bound its own port.
    #[test]
    fn a_port_a_reuseport_engine_left_is_passed_over_not_refused() {
        let Some(block) = claimed_block() else {
            return;
        };
        let first = block.first;
        linger_on(first, Reuse::Port).unwrap();

        let waited = wait_for_first_choice("dense-test", first, short()).unwrap();
        let passed = pass_over(
            "dense-test",
            first,
            &[],
            &|port| block.contains(port),
            in_use(),
        )
        .unwrap();

        assert!(waited.is_some(), "the first choice is not free");
        assert!(
            (first.get() + 1..=first.get() + WINDOW).contains(&passed.get()),
            "{first:?} then {passed:?}"
        );
        assert!(standing(passed).is_ok_and(|standing| matches!(standing, Standing::Free)));
    }

    /// The mirrored direction, which the supervisor's own check could not see: after llama.cpp or a
    /// Python engine (`SO_REUSEADDR`) the unpatched NInfer cannot bind for a minute either.
    #[test]
    fn a_port_a_reuseaddr_engine_left_is_passed_over_too() {
        let first = lingering_port(Reuse::Address);

        let waited = wait_for_first_choice("dense-test", first, short()).unwrap();

        assert!(
            waited.is_some(),
            "the strict bind sees what the standard library's bind passes"
        );
        assert!(TcpListener::bind(("127.0.0.1", first.get())).is_ok());
    }

    #[test]
    fn a_port_something_answers_on_is_refused_with_the_words_it_always_had() {
        let first = Port::from(reserve_port());
        let _holder = TcpListener::bind(("127.0.0.1", first.get())).unwrap();

        let waited = wait_for_first_choice("dense-test", first, short())
            .unwrap_err()
            .to_string();
        let admitted = refuse_answered_within("dense-test", first, SHORT)
            .unwrap_err()
            .to_string();

        for refusal in [waited, admitted] {
            assert_eq!(
                refusal,
                format!(
                    "refusing to start model=dense-test: 127.0.0.1:{} is unavailable: \
                     Address already in use (os error 98)",
                    first.get()
                )
            );
        }
    }

    #[test]
    fn a_port_that_only_lingers_is_not_refused_at_admission() {
        let first = lingering_port(Reuse::Port);

        assert!(refuse_answered_within("dense-test", first, SHORT).is_ok());
    }

    #[test]
    fn a_listener_that_goes_away_within_the_patience_gives_the_first_choice_itself() {
        let first = Port::from(reserve_port());
        let holder = TcpListener::bind(("127.0.0.1", first.get())).unwrap();
        let (release, released) = mpsc::channel::<()>();
        let releaser = std::thread::spawn(move || {
            released.recv().unwrap();
            drop(holder);
        });
        assert!(
            matches!(standing(first), Ok(Standing::Answered(_))),
            "a listener answers a connection"
        );
        release.send(()).unwrap();

        let waited = wait_for_first_choice("dense-test", first, Patience::LAUNCH);

        releaser.join().unwrap();
        assert!(matches!(waited, Ok(None)), "{waited:?}");
    }

    /// A socket that is bound and not listening refuses a connection as a lingering port does; it
    /// is what a forked child holds for the moment before it execs, and it must not move the port.
    /// The socket closes when the test says so, after it has been seen to refuse, and the wait has
    /// a patience far longer than the close needs, so that no timing of the test's threads decides
    /// the outcome.
    #[test]
    fn a_bound_copy_that_closes_within_the_patience_gives_the_first_choice_itself() {
        let first = Port::from(reserve_port());
        let socket = TcpSocket::new_v4().unwrap();
        socket
            .bind(std::net::SocketAddr::from(([127, 0, 0, 1], first.get())))
            .unwrap();
        let (release, released) = mpsc::channel::<()>();
        let releaser = std::thread::spawn(move || {
            released.recv().unwrap();
            drop(socket);
        });
        assert!(
            matches!(standing(first), Ok(Standing::Lingering(_))),
            "a bound socket that does not listen refuses a connection"
        );
        release.send(()).unwrap();

        let waited = wait_for_first_choice(
            "dense-test",
            first,
            Patience {
                lingering: Duration::from_secs(10),
                answered: Duration::from_secs(10),
            },
        );

        releaser.join().unwrap();
        assert!(matches!(waited, Ok(None)), "{waited:?}");
    }

    #[test]
    fn the_ports_the_catalog_gives_out_itself_are_skipped() {
        let Some(block) = claimed_block() else {
            return;
        };
        let first = block.first;
        // Hold the first two candidates as the catalog's own ports: they are free, and not taken.
        let kept = [Port::from(first.get() + 1), Port::from(first.get() + 2)];

        let passed = first_free_after(first, &kept, &|_| true).unwrap();

        assert_eq!(passed.get(), first.get() + 3);
    }

    #[test]
    fn a_window_with_no_free_port_refuses_naming_the_first_choice() {
        let Some(block) = claimed_block() else {
            return;
        };
        let first = block.first;
        for offset in 0..=WINDOW {
            linger_on(Port::from(first.get() + offset), Reuse::Address).unwrap();
        }

        assert_eq!(first_free_after(first, &[], &|_| true), None);
        let refusal = pass_over("dense-test", first, &[], &|_| true, in_use())
            .unwrap_err()
            .to_string();

        assert!(
            refusal.starts_with(&format!(
                "refusing to start model=dense-test: 127.0.0.1:{} is unavailable",
                first.get()
            )),
            "{refusal}"
        );
    }

    /// The backend port of a public port is the place of that port's engine, and another daemon
    /// may serve there with its engine not listening yet (it sleeps, or it loads). The window does
    /// not take such a port, and takes it again once nothing serves there.
    #[test]
    fn a_port_another_daemons_gateway_stands_for_is_passed_over() {
        let Some(block) = claimed_block() else {
            return;
        };
        let (first, public) = (block.first, block.public.get());
        let next = TcpListener::bind(("127.0.0.1", public + 1)).unwrap();
        let after = TcpListener::bind(("127.0.0.1", public + 2)).unwrap();

        let passed = first_free_after(first, &[], &|_| true).unwrap();
        assert_eq!(passed.get(), first.get() + 3, "{first:?} then {passed:?}");

        drop(next);
        drop(after);
        let passed = first_free_after(first, &[], &|_| true).unwrap();
        assert_eq!(passed.get(), first.get() + 1, "nothing serves there now");
    }

    /// The seam of a test cannot hide that rule: what a supervisor lets a launch take is asked
    /// after it, so a port the seam allows and a neighbour's gateway stands for stays passed over.
    #[test]
    fn a_seam_that_allows_everything_still_passes_over_a_neighbours_port() {
        let Some(block) = claimed_block() else {
            return;
        };
        let (first, public) = (block.first, block.public.get());
        let _next = TcpListener::bind(("127.0.0.1", public + 1)).unwrap();

        let passed = pass_over("dense-test", first, &[], &|_| true, in_use()).unwrap();

        assert_eq!(passed.get(), first.get() + 2);
    }

    /// The public port is the inverse of the derivation, everywhere, the wrap above 55535 included.
    #[test]
    fn the_public_port_inverts_the_derivation_of_the_backend_port() {
        for public in [1, 8081, 18089, 22000, 55535, 55536, 65534, 65535] {
            let public = Port::from(public);
            let private = private_port(public).unwrap();
            assert_eq!(public_port_of(private), Some(public), "{public:?}");
        }
        assert_eq!(public_port_of(Port::from(0)), None);
    }

    /// What a foreign listener meets from a launch that waits for its port: a connection to
    /// decide, one to end the wait, and not one per recheck. The waits here are 80 rechecks long.
    #[test]
    fn a_foreign_listener_is_connected_to_a_few_times_not_once_per_recheck() {
        const AT_MOST: usize = 2;
        let first = Port::from(reserve_port());
        let foreign = TcpListener::bind(("127.0.0.1", first.get())).unwrap();
        foreign.set_nonblocking(true).unwrap();
        let patience = Duration::from_millis(400);

        let waited = wait_for_first_choice(
            "dense-test",
            first,
            Patience {
                lingering: patience,
                answered: patience,
            },
        );
        let met_waiting = connections_met(&foreign);
        let admitted = refuse_answered_within("dense-test", first, patience);
        let met_admitting = connections_met(&foreign);

        assert!(waited.is_err() && admitted.is_err(), "both refuse");
        for met in [met_waiting, met_admitting] {
            assert!((1..=AT_MOST).contains(&met), "{met} connections");
        }
    }

    /// The connections a listener that nobody accepts on has been made, taken off its queue.
    fn connections_met(listener: &TcpListener) -> usize {
        std::iter::from_fn(|| listener.accept().ok()).count()
    }
}

/// The fake engine behind the gateway: it listens with `SO_REUSEPORT` only (what upstream NInfer's
/// `cpp-httplib` sets), answers every request with its own port and closes the connection **first**,
/// as an engine that answers `Connection: close` does, and writes `launch <port>` to `LOG` when it
/// starts. Killed by the stop, it leaves those connections lingering on its port.
const REUSEPORT_ENGINE: &str = r#"#!/usr/bin/env python3
import socket,sys,threading
args=sys.argv[1:]
port=int(args[args.index('--port')+1])
with open(LOG,'a') as f: f.write('launch %d\n'%port)
print('main: starting the main loop...',file=sys.stderr,flush=True)
print('srv  update_slots: all slots are idle',file=sys.stderr,flush=True)
def serve(c):
    data=b''
    while b'\r\n\r\n' not in data:
        chunk=c.recv(65536)
        if not chunk:
            c.close()
            return
        data+=chunk
    head,_,rest=data.partition(b'\r\n\r\n')
    length=0
    for line in head.split(b'\r\n')[1:]:
        name,_,value=line.partition(b':')
        if name.strip().lower()==b'content-length': length=int(value)
    while len(rest)<length:
        chunk=c.recv(65536)
        if not chunk: break
        rest+=chunk
    body=('{"status":"ok","port":%d}'%port).encode()
    c.sendall(b'HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: %d\r\n\r\n'%len(body)+body)
    c.close()
s=socket.socket()
s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEPORT,1)
s.bind(('127.0.0.1',port))
s.listen(16)
while True:
    c,_=s.accept()
    threading.Thread(target=serve,args=(c,),daemon=True).start()
"#;

/// A supervisor behind a real gateway on a claimed block of ports, whose engine is
/// [`REUSEPORT_ENGINE`]. The block holds the first backend port and every port the window can
/// take after it, so no other test's draw lands there, and the supervisor is held to it. `policy`
/// is the hibernation policy the gate runs under; its clock is the test's.
struct Rig {
    _temp: TempDir,
    log: PathBuf,
    owner: Arc<Mutex<Supervisor>>,
    admission: crate::hibernation::Hibernation,
    clock: Arc<Mutex<Duration>>,
    public: u16,
    _block: GatewayBlock,
}

impl Rig {
    /// `None` after the reason has been said when this host cannot claim a block.
    fn new(policy: &HibernationPolicy) -> Option<Self> {
        let block = claimed_block()?;
        let public = block.public.get();
        let temp = TempDir::new("port-lingering");
        let log = temp.join("engine.log");
        let script = REUSEPORT_ENGINE.replace("LOG", &format!("{:?}", log.display().to_string()));
        let mut config = config_with_fake_server(&temp, &script);
        config.settings.default_port = block.public;
        let clock = Arc::new(Mutex::new(Duration::ZERO));
        let reader = clock.clone();
        let mut supervisor = Supervisor::new(config, None);
        let window = block.range();
        supervisor.take_backend_ports_from_for_test(move |port| window.contains(&port.get()));
        supervisor.lease.set_blind_wait_for_test(Duration::ZERO);
        supervisor.fake().on_release_sample(|_| None);
        supervisor.fake().on_free_mib(|| Ok(Mib::from(u64::MAX)));
        supervisor
            .sleep
            .set_admission_for_test(crate::hibernation::Hibernation::with_clock(
                policy.clone(),
                Arc::new(move || *reader.lock_recover()),
            ));
        let owner = Arc::new(Mutex::new(supervisor));
        let admission = owner.lock_recover().sleep.admission();
        let events = owner.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
        owner
            .lock_recover()
            .configure_gateway(gateway, policy, temp.join("preferences.json"))
            .unwrap();
        owner.lock_recover().start_fallback().unwrap();
        wait_loaded(&owner);
        Some(Self {
            _temp: temp,
            log,
            owner,
            admission,
            clock,
            public,
            _block: block,
        })
    }

    /// The port the gateway derives from the public one: where an engine listens when it can.
    fn first_choice(&self) -> Port {
        Port::from(crate::test_ports::backend_port(self.public))
    }

    fn current_port(&self) -> Port {
        self.owner.lock_recover().current_port().unwrap()
    }

    /// The ports the engine was launched on, in order.
    fn launches(&self) -> Vec<u16> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.strip_prefix("launch "))
            .map(|port| port.parse().unwrap())
            .collect()
    }

    fn switch_to(&self, model: &str) -> crate::supervisor::SwitchOutcome {
        let request = LaunchRequest {
            model: model.to_owned(),
            preset: "balanced".to_owned(),
            port: Some(Port::from(self.public)),
            extra_args: Vec::new(),
        };
        let outcome = self
            .owner
            .lock_recover()
            .switch_outcome(request, EventKind::Switched)
            .unwrap();
        wait_loaded(&self.owner);
        outcome
    }

    /// One request to the public port: the port of the engine that answered it.
    fn served_on(&self) -> u16 {
        let limits = crate::http_lite::Limits::new(Duration::from_secs(30), 1024 * 1024);
        let reply = crate::backend_http::post_json(
            Port::from(self.public),
            "/v1/chat/completions",
            br#"{"messages":[{"role":"user","content":"A"}]}"#,
            &limits,
        )
        .unwrap();
        assert_eq!(reply.status, 200, "{}", reply.status_line);
        let body: serde_json::Value = serde_json::from_str(reply.text().unwrap()).unwrap();
        u16::try_from(body["port"].as_u64().unwrap()).unwrap()
    }

    fn status_backend_port(&self) -> u64 {
        self.owner.lock_recover().status_value()["backend_port"]
            .as_u64()
            .unwrap()
    }

    /// The gate's clock at `secs`, then one maintenance tick.
    fn idle_until(&self, secs: u64) {
        *self.clock.lock_recover() = Duration::from_secs(secs);
        self.owner.lock_recover().maintain_hibernation();
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.owner.lock_recover().shutdown();
    }
}

mod behind_the_gateway {
    use super::*;

    /// The defect: a model ran on an engine that listens with `SO_REUSEPORT` only, and the next
    /// switch failed in two seconds and ended `stopped failed`. It switches now, on the next port.
    #[test]
    fn a_switch_after_a_reuseport_engine_takes_the_next_port_and_the_gateway_follows() {
        let Some(rig) = Rig::new(&HibernationPolicy::default()) else {
            return;
        };
        let first = rig.first_choice();
        assert_eq!(
            rig.current_port(),
            first,
            "nothing lingered before the first launch"
        );
        assert_eq!(rig.served_on(), first.get());

        let outcome = rig.switch_to("dense-test");

        assert_eq!(outcome.active_model, "dense-test", "{outcome:?}");
        assert_eq!(outcome.fallback_cause, None);
        assert_eq!(
            TcpListener::bind(("127.0.0.1", first.get()))
                .unwrap_err()
                .kind(),
            ErrorKind::AddrInUse,
            "the stopped engine's connections still hold the first choice"
        );
        let settled = rig.current_port();
        assert!(
            (first.get() + 1..=first.get() + WINDOW).contains(&settled.get()),
            "{first:?} then {settled:?}"
        );
        assert_eq!(rig.launches(), [first.get(), settled.get()]);
        assert_eq!(rig.served_on(), settled.get(), "the gateway forwards to it");
        assert_eq!(rig.status_backend_port(), u64::from(settled.get()));
    }

    /// Back to the first model within the minute: the port it left lingers, and so does the one
    /// the second model left, so the launch settles on a third.
    #[test]
    fn switching_back_and_forth_keeps_finding_a_port_and_never_lands_on_a_lingering_one() {
        let Some(rig) = Rig::new(&HibernationPolicy::default()) else {
            return;
        };
        let first = rig.first_choice();

        rig.switch_to("dense-test");
        let second = rig.current_port();
        let outcome = rig.switch_to(FALLBACK_MODEL_KEY);
        let third = rig.current_port();

        assert_eq!(outcome.fallback_cause, None);
        assert_ne!(second, first);
        assert!(
            ![first, second].contains(&third),
            "{first:?} {second:?} {third:?}"
        );
        assert_eq!(rig.launches(), [first.get(), second.get(), third.get()]);
        assert_eq!(rig.served_on(), third.get());
    }

    /// Two daemons on one host serve from public ports close together, so the engine port of the
    /// one is next to the engine port of the other. The window of a moved engine does not take the
    /// port a neighbour's gateway stands for: that daemon's next launch would be refused for as
    /// long as this engine ran, and its engine, loading, would lose the port to this one.
    #[test]
    fn a_moved_engine_does_not_take_the_port_of_a_neighbouring_daemons_engine() {
        let Some(rig) = Rig::new(&HibernationPolicy::default()) else {
            return;
        };
        let first = rig.first_choice();
        let neighbour = TcpListener::bind(("127.0.0.1", rig.public + 1)).unwrap();

        let outcome = rig.switch_to("dense-test");

        assert_eq!(outcome.fallback_cause, None, "{outcome:?}");
        let settled = rig.current_port();
        assert_eq!(
            settled.get(),
            first.get() + 2,
            "the port next to the first choice is the neighbour's engine's"
        );
        assert_eq!(rig.launches(), [first.get(), settled.get()]);
        assert_eq!(rig.served_on(), settled.get());
        drop(neighbour);
    }

    /// A port something answers on is refused before the old model stops, with the words of
    /// before, and the old model keeps serving.
    #[test]
    fn a_first_choice_something_answers_on_refuses_the_switch_and_the_old_model_serves() {
        let Some(rig) = Rig::new(&HibernationPolicy::default()) else {
            return;
        };
        let before = rig.current_port();
        let other = crate::test_ports::reserve_gateway_port_claimed(true);
        let taken = Port::from(crate::test_ports::backend_port(other));
        let _foreign = TcpListener::bind(("127.0.0.1", taken.get())).unwrap();
        let request = LaunchRequest {
            model: "dense-test".to_owned(),
            preset: "balanced".to_owned(),
            port: Some(Port::from(other)),
            extra_args: Vec::new(),
        };

        let error = rig
            .owner
            .lock_recover()
            .switch_outcome(request, EventKind::Switched)
            .unwrap_err()
            .to_string();

        assert!(
            error.contains(&format!(
                "refusing to start model=dense-test: 127.0.0.1:{} is unavailable: \
                 Address already in use",
                taken.get()
            )),
            "{error}"
        );
        assert_eq!(rig.current_port(), before, "nothing was stopped");
        assert_eq!(rig.served_on(), before.get());
        assert!(
            rig.owner
                .lock_recover()
                .events_json()
                .contains("model_start_refused")
        );
    }

    /// The wake of a model that slept: its launch settles the port as any other, and the request
    /// that woke it is forwarded there.
    #[test]
    fn a_wake_after_a_reuseport_engine_settles_the_next_port_and_serves_the_request() {
        let policy = HibernationPolicy {
            enabled: true,
            idle_minutes: 1,
            ..Default::default()
        };
        let Some(rig) = Rig::new(&policy) else {
            return;
        };
        let first = rig.first_choice();
        assert_eq!(rig.served_on(), first.get());
        wait_until("no admitted request", PATIENCE, || {
            rig.admission.admitted_requests() == 0
        });

        rig.idle_until(60);
        assert_eq!(rig.admission.phase(), Phase::Sleeping, "the model slept");
        assert!(rig.owner.lock_recover().current_port().is_none());

        let served = rig.served_on();
        wait_loaded(&rig.owner);

        let settled = rig.current_port();
        assert_ne!(settled, first, "the first choice lingers after the sleep");
        assert_eq!(
            served,
            settled.get(),
            "the wake's request went to the new port"
        );
        assert_eq!(rig.launches(), [first.get(), settled.get()]);
        assert_eq!(rig.status_backend_port(), u64::from(settled.get()));
    }
}
