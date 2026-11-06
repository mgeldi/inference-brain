//! Pre-start hooks: ask a GPU tenant outside Inference Brain to let go before a primary model starts.
//!
//! A hook is one best-effort `POST` to a loopback URL, sent before the running
//! model is stopped, so a tenant that holds device memory (a voice assistant, a
//! tool) can free it before the replacement allocates. Inference Brain never waits on a
//! broken tenant: a refused connection means the tenant is not running, and a
//! timeout, transport error or non-2xx answer is reported and ignored. Approval
//! sidecars do not invoke these hooks.

use crate::config::PreStartHook;
use crate::config::pre_start_hook::Target;
use crate::http_lite::{self, HttpError, Limits, Request, Transport};
use crate::telemetry::EventKind;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// What one hook run found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HookOutcome {
    /// The tenant answered 2xx.
    Released { status: u16 },
    /// Nothing listens: the tenant is not running, so there is nothing to free.
    NotRunning,
    /// Timeout, transport error or a non-2xx answer. The start continues.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HookReport {
    pub name: String,
    pub outcome: HookOutcome,
    pub elapsed: Duration,
}

impl PreStartHook {
    fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms)
    }

    /// Send the request and wait up to `timeout_ms` for the answer.
    pub(crate) fn run(&self, requested_model: &str, generation: u64, reason: &str) -> HookReport {
        let started = Instant::now();
        let body = serde_json::json!({
            "requested_model": requested_model,
            "generation": generation,
            "reason": reason,
        })
        .to_string();
        let outcome = post(&self.target, &body, self.timeout());
        HookReport {
            name: self.name.clone(),
            outcome,
            elapsed: started.elapsed(),
        }
    }
}

/// Run every hook that applies to `model_key`, in configuration order.
pub(crate) fn run_for_start(
    hooks: &[PreStartHook],
    model_key: &str,
    generation: u64,
    reason: &str,
) -> Vec<HookReport> {
    hooks
        .iter()
        .filter(|hook| hook.applies_to(model_key))
        .map(|hook| hook.run(model_key, generation, reason))
        .collect()
}

/// The `reason` a hook receives for the lifecycle event that starts a model.
/// Unlisted events pass through unchanged so a new start path is never mislabeled.
pub(crate) fn reason_for_event(event: EventKind) -> &'static str {
    match event {
        EventKind::Switched => "switch",
        EventKind::Restarted => "restart",
        EventKind::ModeChanged => "mode",
        EventKind::LeaseResumed => "resume",
        EventKind::FallbackAfterFailure | EventKind::FallbackStarted => "fallback",
        EventKind::FallbackStartedAfterUnexpectedExit
        | EventKind::ContextProbeRestored
        | EventKind::Recovered => "recover",
        EventKind::Started | EventKind::DefaultStarted | EventKind::LastModelStarted => "start",
        other => other.as_str(),
    }
}

fn post(target: &Target, body: &str, timeout: Duration) -> HookOutcome {
    let started = Instant::now();
    let length = body.len().to_string();
    let headers = [
        ("Host", target.host_header.as_str()),
        ("User-Agent", "inference-brain"),
        ("Content-Type", "application/json"),
        ("Content-Length", length.as_str()),
        ("Connection", "close"),
    ];
    let request = Request {
        method: "POST",
        path: &target.path,
        headers: &headers,
        body: body.as_bytes(),
    };
    let timed_out = || HookOutcome::Failed(format!("no answer within {} ms", timeout.as_millis()));
    let mut last_error = None;
    for address in &target.addresses {
        let Some(budget) = timeout
            .checked_sub(started.elapsed())
            .filter(|remaining| !remaining.is_zero())
        else {
            return timed_out();
        };
        let transport = Transport::Tcp(SocketAddr::new(*address, target.port.get()));
        match http_lite::send(
            &transport,
            &request,
            &Limits::new(budget, MAX_RESPONSE_BYTES),
        ) {
            Ok(response) => return classify(response.status),
            // Loopback answers a closed port at once: the tenant is not running.
            Err(HttpError::Refused(_)) => {}
            Err(HttpError::Connect(error)) => last_error = Some(error),
            Err(HttpError::Timeout) => return timed_out(),
            Err(error) => return HookOutcome::Failed(error.to_string()),
        }
    }
    match last_error {
        Some(error) => HookOutcome::Failed(error),
        None => HookOutcome::NotRunning,
    }
}

fn classify(status: u16) -> HookOutcome {
    if (200..300).contains(&status) {
        HookOutcome::Released { status }
    } else {
        HookOutcome::Failed(format!("HTTP {status}"))
    }
}

#[cfg(all(test, unix))]
pub(crate) mod test_server {
    //! A throwaway loopback HTTP server for hook tests.
    use crate::sync::LockExt;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    #[derive(Clone, Debug)]
    pub(crate) struct Received {
        pub request_line: String,
        pub body: String,
    }

    pub(crate) struct Server {
        pub port: u16,
        pub received: Arc<Mutex<Vec<Received>>>,
        handle: Option<JoinHandle<()>>,
        stop: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Server {
        /// `respond` runs for each request (after it is recorded) and returns the
        /// status to answer with; it may sleep to simulate a slow tenant or
        /// inspect the world at the moment the hook arrives.
        pub(crate) fn start(respond: impl Fn(&Received) -> u16 + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let received = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let handle = {
                let received = Arc::clone(&received);
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || serve(&listener, &received, &stop, &respond))
            };
            Self {
                port,
                received,
                handle: Some(handle),
                stop,
            }
        }

        pub(crate) fn url(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}{path}", self.port)
        }

        pub(crate) fn requests(&self) -> Vec<Received> {
            self.received.lock_recover().clone()
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    /// Answers the requests that arrive on `listener` until `stop` is set, recording each.
    fn serve(
        listener: &TcpListener,
        received: &Mutex<Vec<Received>>,
        stop: &std::sync::atomic::AtomicBool,
        respond: &impl Fn(&Received) -> u16,
    ) {
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let Some(request) = read_request(&mut stream) else {
                continue;
            };
            received.lock_recover().push(request.clone());
            let status = respond(&request);
            let body = "{\"released\":true}";
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    }

    pub(super) fn read_request(stream: &mut std::net::TcpStream) -> Option<Received> {
        let mut data = Vec::new();
        let mut buffer = [0_u8; 1024];
        loop {
            let read = stream.read(&mut buffer).ok()?;
            if read == 0 {
                return None;
            }
            data.extend_from_slice(&buffer[..read]);
            let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&data[..end]).to_string();
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if data.len() >= end + 4 + length {
                return Some(Received {
                    request_line: head.lines().next().unwrap_or_default().to_string(),
                    body: String::from_utf8_lossy(&data[end + 4..end + 4 + length]).to_string(),
                });
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::test_server::Server;
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn hook(url: &str, timeout_ms: u64) -> PreStartHook {
        PreStartHook::new(
            "tenant".to_string(),
            url.to_string(),
            Some(timeout_ms),
            vec!["tenant-model".to_string()],
        )
        .unwrap()
    }

    #[test]
    fn posts_the_documented_body_and_accepts_2xx() {
        let server = Server::start(|_| 200);
        let report = hook(&server.url("/api/gpu/release"), 5_000).run("big-model", 7, "switch");

        assert_eq!(report.outcome, HookOutcome::Released { status: 200 });
        let received = server.requests();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].request_line, "POST /api/gpu/release HTTP/1.1");
        let body: serde_json::Value = serde_json::from_str(&received[0].body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"requested_model": "big-model", "generation": 7, "reason": "switch"})
        );
    }

    /// The request bytes a tenant has always seen: the tenant's own `Host`, the client's
    /// name, the JSON pair and the close.
    #[test]
    fn the_hook_request_keeps_its_bytes() {
        let server = crate::testkit::serve_once(vec![crate::testkit::http_ok("{}")]);
        let port = server.port;

        let report = hook(
            &format!("http://127.0.0.1:{port}/api/gpu/release?x=1"),
            5_000,
        )
        .run("big-model", 7, "switch");

        assert_eq!(report.outcome, HookOutcome::Released { status: 200 });
        let body = r#"{"requested_model":"big-model","generation":7,"reason":"switch"}"#;
        let requests: Vec<String> = server
            .requests()
            .iter()
            .map(|request| String::from_utf8_lossy(request).into_owned())
            .collect();
        assert_eq!(
            requests,
            vec![format!(
                "POST /api/gpu/release?x=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUser-Agent: inference-brain\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )]
        );
    }

    #[test]
    fn a_204_answer_without_a_body_counts_as_released() {
        let server = Server::start(|_| 204);
        let report = hook(&server.url("/release"), 5_000).run("m", 1, "start");
        assert_eq!(report.outcome, HookOutcome::Released { status: 204 });
    }

    /// The reply is read by the one shared client, which refuses a declared length no reply
    /// of the allowed size could have at once. The status of a reply that cannot be read is
    /// no answer: before the shared client, such a reply still counted by its status.
    #[test]
    fn a_declared_body_beyond_the_response_cap_is_a_failure() {
        for (status, keep_open) in [(200, false), (503, true)] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                answer_with_oversized_declaration(&listener, status, keep_open);
            });

            let report =
                hook(&format!("http://127.0.0.1:{port}/release"), 500).run("m", 1, "switch");
            handle.join().unwrap();

            assert_eq!(
                report.outcome,
                HookOutcome::Failed(format!(
                    "response exceeds byte limit ({MAX_RESPONSE_BYTES})"
                )),
                "status {status}"
            );
        }
    }

    /// Accepts one request and answers `status` with a body length no response may declare,
    /// then keeps the connection open for a while when `keep_open`.
    fn answer_with_oversized_declaration(listener: &TcpListener, status: u16, keep_open: bool) {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        assert!(super::test_server::read_request(&mut stream).is_some());
        write!(
            stream,
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            usize::MAX
        )
        .unwrap();
        if keep_open {
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// The reply is read by the one shared client, so its framing rules apply: a chunked
    /// 200 is a failure to read the answer, not a release.
    #[test]
    fn pre_start_hook_rejects_a_chunked_reply() {
        let server = crate::testkit::serve_once(vec![
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n2\r\nOK\r\n0\r\n\r\n"
                .to_vec(),
        ]);

        let report =
            hook(&format!("http://127.0.0.1:{}/release", server.port), 5_000).run("m", 1, "switch");

        assert_eq!(
            report.outcome,
            HookOutcome::Failed("unsupported Transfer-Encoding: chunked".to_string())
        );
    }

    #[test]
    fn non_2xx_answers_are_failures() {
        for status in [301, 404, 500, 503] {
            let server = Server::start(move |_| status);
            let report = hook(&server.url("/release"), 5_000).run("m", 1, "switch");
            assert_eq!(
                report.outcome,
                HookOutcome::Failed(format!("HTTP {status}")),
                "status {status}"
            );
        }
    }

    #[test]
    fn connection_refused_means_not_running_and_returns_fast() {
        // A pool port, kept: the test needs a port at which **nothing listens**, so the number
        // must not be one the kernel chose and released — a parallel test's fake server can be
        // handed a free ephemeral number at any moment, and a listener there is a connection the
        // hook accepts instead of a refusal.
        let port = crate::test_ports::reserve_port();
        let started = Instant::now();
        let report =
            hook(&format!("http://127.0.0.1:{port}/release"), 20_000).run("m", 1, "switch");

        assert_eq!(report.outcome, HookOutcome::NotRunning);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "refused must not wait for the timeout"
        );
    }

    #[test]
    fn localhost_refused_on_every_family_is_not_running() {
        // A pool port, kept, for the same reason as above: nothing may listen here.
        let port = crate::test_ports::reserve_port();
        let report = hook(&format!("http://localhost:{port}/release"), 5_000).run("m", 1, "switch");
        assert_eq!(report.outcome, HookOutcome::NotRunning);
    }

    #[test]
    fn a_slow_tenant_is_cut_off_at_the_timeout() {
        let server = Server::start(|_| {
            std::thread::sleep(Duration::from_millis(1_500));
            200
        });
        let started = Instant::now();
        let report = hook(&server.url("/release"), 300).run("m", 1, "switch");

        assert!(
            matches!(report.outcome, HookOutcome::Failed(_)),
            "{report:?}"
        );
        assert!(
            started.elapsed() < Duration::from_millis(1_200),
            "timeout must bound the wait, took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_listener_that_never_answers_is_bounded() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let started = Instant::now();
        let report = hook(&format!("http://127.0.0.1:{port}/release"), 250).run("m", 1, "switch");

        assert!(
            matches!(report.outcome, HookOutcome::Failed(_)),
            "{report:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(listener);
    }

    #[test]
    fn a_server_that_closes_without_answering_is_a_failure() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 1024];
            let _ = stream.read(&mut buffer);
        });
        let report = hook(&format!("http://127.0.0.1:{port}/release"), 3_000).run("m", 1, "switch");
        handle.join().unwrap();

        assert!(
            matches!(report.outcome, HookOutcome::Failed(_)),
            "{report:?}"
        );
    }

    #[test]
    fn skip_models_exclude_a_start_and_others_still_run() {
        let server = Server::start(|_| 200);
        let hooks = vec![hook(&server.url("/release"), 5_000)];

        assert!(run_for_start(&hooks, "tenant-model", 1, "switch").is_empty());
        assert!(server.requests().is_empty());
        let reports = run_for_start(&hooks, "other-model", 2, "restart");
        assert_eq!(reports.len(), 1);
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn every_start_event_maps_to_a_documented_reason() {
        for (event, reason) in [
            (EventKind::Switched, "switch"),
            (EventKind::Restarted, "restart"),
            (EventKind::ModeChanged, "mode"),
            (EventKind::LeaseResumed, "resume"),
            (EventKind::FallbackAfterFailure, "fallback"),
            (EventKind::FallbackStarted, "fallback"),
            (EventKind::FallbackStartedAfterUnexpectedExit, "recover"),
            (EventKind::ContextProbeRestored, "recover"),
            (EventKind::Recovered, "recover"),
            (EventKind::Started, "start"),
            (EventKind::DefaultStarted, "start"),
            (EventKind::LastModelStarted, "start"),
            // A kind with no documented reason passes through as its own word.
            (EventKind::HibernationWake, "hibernation_wake"),
        ] {
            assert_eq!(reason_for_event(event), reason, "{event}");
        }
    }
}
