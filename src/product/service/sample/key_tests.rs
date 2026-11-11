//! The Test button against a daemon that guards its public port: the token the port asks for is
//! read from the keyring, rides the request as a bearer and nowhere else, a port without a token
//! gets none, and every failure is words and a code, never the gateway's raw JSON.
//!
//! The daemon is a fake on a Unix socket that answers `GET /status` and `GET /gateway`; the port
//! is a loopback server that plays back the answers of the real gateway (its refusals are the
//! bodies `inference_gateway::reply` writes); the keyring is a table the service was opened with.
//! The real gateway is driven in `inference_gateway::sample_client_tests`.
use super::super::control_tests::{catalog_with_default_port, reply};
use super::*;
use crate::credentials::{CredentialSource, Keyring};
use crate::platform::ipc::UnixListener;
use crate::product::ProductPaths;
use crate::sync::LockExt;
use crate::testkit::{TempDir, http_ok, reserve_port, serve_once};
use serde_json::json;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// A synthetic token, in the shape of one, that a leak would be caught by.
const TOKEN: &str = "ib_test_gateway_token_5c1e9a0b7d3f2468";

/// What the keyring answers for the gateway's credential.
#[derive(Clone, Copy)]
enum Answer {
    Token,
    Missing,
    Locked,
}

/// A keyring that answers from a table and records the names it was asked for.
struct Table {
    answer: Answer,
    asked: Mutex<Vec<String>>,
}

impl CredentialSource for Table {
    fn read(&self, name: &str) -> Result<String, CredentialError> {
        self.asked.lock_recover().push(name.to_owned());
        match self.answer {
            Answer::Token => Ok(TOKEN.to_owned()),
            Answer::Missing => Err(CredentialError::Missing {
                name: name.to_owned(),
            }),
            Answer::Locked => Err(CredentialError::Unreadable {
                name: name.to_owned(),
                detail: "`secret-tool lookup` exited 2: the Secret Service is locked".to_owned(),
            }),
        }
    }
}

/// A daemon that answers the two reads of a sample (`GET /status`, `GET /gateway`) on a socket in
/// `dir`; the handle yields the request lines it saw.
fn daemon(dir: &TempDir, port: u16, auth: &str) -> (PathBuf, JoinHandle<Vec<String>>) {
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let status = reply(
        "200 OK",
        &format!(r#"{{"startup":{{"state":"ready"}},"model":"primary","port":{port}}}"#),
    );
    let gateway = reply(
        "200 OK",
        &format!(
            r#"{{"listening":true,"address":"127.0.0.1","port":{port},"auth":"{auth}","lan_exposed":false}}"#
        ),
    );
    let handle = std::thread::spawn(move || {
        let mut lines = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            let line = String::from_utf8_lossy(&request)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned();
            let answer = if line.starts_with("GET /gateway") {
                &gateway
            } else {
                &status
            };
            stream.write_all(answer).unwrap();
            lines.push(line);
        }
        lines
    });
    (socket, handle)
}

/// A service over a catalog with the model `primary`, whose daemon guards its port as `auth`
/// says and whose keyring answers `answer`.
fn service(
    tmp: &TempDir,
    port: u16,
    auth: &str,
    answer: Answer,
) -> (ProductService, Arc<Table>, JoinHandle<Vec<String>>) {
    let (socket, daemon) = daemon(tmp, port, auth);
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.socket = socket;
    crate::product::storage::ensure_private_layout(&paths).unwrap();
    crate::product::storage::write_private(
        &paths.catalog,
        catalog_with_default_port(tmp, u64::from(port)).as_bytes(),
    )
    .unwrap();
    let table = Arc::new(Table {
        answer,
        asked: Mutex::new(Vec::new()),
    });
    let keyring = Keyring::standing_in(Arc::clone(&table) as Arc<dyn CredentialSource + Send>);
    let service = ProductService::open(paths, "unused-control-binary".into())
        .unwrap()
        .with_keyring(keyring);
    (service, table, daemon)
}

/// The refusal the real gateway writes, byte for byte the body of `inference_gateway::reply`.
fn gateway_refusal(status: &str, code: &str, message: &str) -> Vec<u8> {
    reply(
        status,
        &format!(
            r#"{{"error":{{"message":"{message}","type":"inference_gateway","code":"{code}"}}}}"#
        ),
    )
}

fn header_of(request: &str, name: &str) -> Option<String> {
    request.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}

#[test]
fn the_test_sends_the_gateway_token_as_a_bearer_and_the_answer_comes_back() {
    let tmp = TempDir::new("sample-key");
    let port = serve_once(vec![http_ok(
        r#"{"choices":[{"message":{"content":"pong"}}]}"#,
    )]);
    let (service, table, _daemon) = service(&tmp, port.port, "token", Answer::Token);
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let (result, message) = service.sample("primary", "ping", &job).unwrap();

    assert_eq!(result, json!({"model": "primary", "response": "pong"}));
    assert_eq!(message, "Local sample inference completed");
    let request = String::from_utf8(port.requests().remove(0)).unwrap();
    assert_eq!(
        header_of(&request, "authorization").as_deref(),
        Some(format!("Bearer {TOKEN}").as_str()),
        "{request}"
    );
    assert_eq!(*table.asked.lock_recover(), ["gateway-token"]);
    // The token is in the request and in nothing the window is handed.
    assert!(!result.to_string().contains(TOKEN));
    assert!(!message.contains(TOKEN));
    assert!(!format!("{:?}", service.snapshot().jobs).contains(TOKEN));
}

#[test]
fn a_port_that_asks_for_no_token_is_sent_none() {
    let tmp = TempDir::new("sample-key");
    let port = serve_once(vec![http_ok(
        r#"{"choices":[{"message":{"content":"pong"}}]}"#,
    )]);
    let (service, table, _daemon) = service(&tmp, port.port, "off", Answer::Token);
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    service.sample("primary", "ping", &job).unwrap();

    let request = String::from_utf8(port.requests().remove(0)).unwrap();
    assert_eq!(header_of(&request, "authorization"), None, "{request}");
    assert!(
        table.asked.lock_recover().is_empty(),
        "a port without a token never makes the keyring answer for one"
    );
}

#[test]
fn a_keyring_without_the_token_ends_the_test_in_words_before_anything_is_sent() {
    let tmp = TempDir::new("sample-key");
    let port = serve_once(vec![http_ok("{}")]);
    let (service, _table, _daemon) = service(&tmp, port.port, "token", Answer::Missing);
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let error = service.sample("primary", "ping", &job).unwrap_err();

    assert!(matches!(error, ProductError::GatewayKeyMissing), "{error}");
    assert!(error.to_string().contains("system key store"), "{error}");
    assert!(error.to_string().contains("background service"), "{error}");
    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "key_missing"}))
    );
    assert!(port.requests().is_empty(), "the port saw nothing");
}

#[test]
fn a_locked_keyring_is_said_in_plain_words_and_its_own_text_stays_out_of_them() {
    let tmp = TempDir::new("sample-key");
    let port = serve_once(vec![http_ok("{}")]);
    let (service, _table, _daemon) = service(&tmp, port.port, "token", Answer::Locked);
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let error = service.sample("primary", "ping", &job).unwrap_err();

    assert!(
        matches!(error, ProductError::GatewayKeyUnreadable),
        "{error}"
    );
    let words = error.to_string();
    assert!(!words.contains("secret-tool"), "{words}");
    assert!(!words.contains("Secret Service"), "{words}");
    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "key_unreadable"}))
    );
    assert!(port.requests().is_empty());
}

#[test]
fn the_ports_refusals_are_words_and_a_code_and_never_the_raw_body() {
    for (code, status, message, words) in [
        (
            "not_authorised",
            "401 Unauthorized",
            "this port demands a bearer token; the request presented none it accepts",
            "did not accept the key of this test",
        ),
        (
            "gateway_token_unavailable",
            "503 Service Unavailable",
            "this port has no bearer token to answer with",
            "Unlock the system key store",
        ),
        (
            "host_forbidden",
            "403 Forbidden",
            "the Host names no address of this port",
            "because of the address it was sent to",
        ),
        (
            "model_switching",
            "503 Service Unavailable",
            "the port is switching models; ask again in half a minute",
            "switching models",
        ),
    ] {
        let tmp = TempDir::new("sample-key");
        let port = serve_once(vec![gateway_refusal(status, code, message)]);
        let (service, _table, _daemon) = service(&tmp, port.port, "token", Answer::Token);
        let job = service.inner.jobs.create("sample", tmp.join("job.log"));

        let error = service.sample("primary", "ping", &job).unwrap_err();

        let text = error.to_string();
        assert!(text.contains(words), "{code}: {text}");
        for raw in ["{", "inference_gateway", code] {
            assert!(!text.contains(raw), "{code}: raw `{raw}` in {text}");
        }
        assert_eq!(error.job_result(), Some(json!({"error_code": code})));
        assert!(!text.contains(TOKEN));
        // The job a window reads carries the same words and the code.
        job.fail(&error);
        let snapshot = service.snapshot().jobs.remove(0);
        assert_eq!(snapshot.error.as_deref(), Some(text.as_str()));
        assert_eq!(snapshot.result, Some(json!({"error_code": code})));
    }
}

#[test]
fn a_model_servers_own_error_stays_as_it_said_it() {
    let tmp = TempDir::new("sample-key");
    let port = serve_once(vec![reply(
        "503 Service Unavailable",
        r#"{"error":"model busy"}"#,
    )]);
    let (service, _table, _daemon) = service(&tmp, port.port, "token", Answer::Token);
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let error = service.sample("primary", "ping", &job).unwrap_err();

    assert!(
        matches!(&error, ProductError::BackendRefused(said) if said == &json!("model busy")),
        "{error}"
    );
    assert_eq!(error.job_result(), None);
}

#[test]
fn a_gateway_body_without_a_known_code_is_the_gateways_sentence_and_no_json() {
    let tmp = TempDir::new("sample-key");
    let port = serve_once(vec![gateway_refusal(
        "500 Internal Server Error",
        "a_code_of_a_later_build",
        "the port is broken in a new way",
    )]);
    let (service, _table, _daemon) = service(&tmp, port.port, "token", Answer::Token);
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let error = service.sample("primary", "ping", &job).unwrap_err();

    // A code this build does not know is not a code of the port: the body is what the server said.
    assert!(matches!(error, ProductError::BackendRefused(_)), "{error}");
}

#[test]
fn a_key_has_no_text_but_its_value_and_says_so_only_in_debug() {
    let key = GatewayKey::new(TOKEN.to_owned());

    assert_eq!(format!("{key:?}"), "GatewayKey([redacted])");
    assert!(!format!("{key:?}").contains(TOKEN));
}

#[test]
fn a_port_nobody_listens_on_is_still_a_request_that_did_not_complete() {
    let tmp = TempDir::new("sample-key");
    let (service, _table, _daemon) = service(&tmp, reserve_port(), "token", Answer::Token);
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let error = service.sample("primary", "ping", &job).unwrap_err();

    assert!(matches!(error, ProductError::LocalRequest(_)), "{error}");
    assert!(!error.to_string().contains(TOKEN));
}
