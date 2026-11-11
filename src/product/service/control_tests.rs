//! `ProductService::control_request` against a fake supervisor on a Unix socket: what a reply
//! becomes for the caller, and the request that went out.
use super::*;
use crate::http_lite::fake_daemon_tests::serve_reply;
use crate::inference_gateway::TOKEN_CREDENTIAL as GATEWAY_TOKEN;
use crate::product::ControlAction;
use crate::testkit::TempDir;
use crate::testkit::credentials::FakeSecretTool;
use serde_json::json;
use std::thread::JoinHandle;

const TIMEOUT: Duration = Duration::from_secs(5);

/// A service whose supervisor socket is `socket`.
fn service_on(tmp: &TempDir, socket: PathBuf) -> ProductService {
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.socket = socket;
    ProductService::open(paths, "unused-control-binary".into()).unwrap()
}

pub(super) fn reply(status: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A supervisor that answers its first request with `response`; the handle yields the request.
fn supervisor_replying(tmp: &TempDir, response: &[u8]) -> (ProductService, JoinHandle<Vec<u8>>) {
    let (socket, server) = serve_reply(tmp, response);
    (service_on(tmp, socket), server)
}

fn request_of(server: JoinHandle<Vec<u8>>) -> String {
    String::from_utf8(server.join().unwrap()).unwrap()
}

#[test]
fn control_request_returns_the_json_body_of_a_2xx() {
    let tmp = TempDir::new("product-control-json");
    let (service, server) = supervisor_replying(&tmp, &reply("200 OK", r#"{"ok":true,"n":3}"#));

    let value = service
        .control_request("GET", "/status", &serde_json::Value::Null, TIMEOUT)
        .unwrap();

    assert_eq!(value, json!({"ok": true, "n": 3}));
    assert!(request_of(server).starts_with("GET /status HTTP/1.1\r\n"));
}

#[test]
fn control_request_wraps_a_non_json_2xx_as_response() {
    let tmp = TempDir::new("product-control-text");
    let (service, _server) = supervisor_replying(&tmp, &reply("200 OK", "plain text"));

    let value = service
        .control_request("GET", "/dashboard", &serde_json::Value::Null, TIMEOUT)
        .unwrap();

    assert_eq!(value, json!({"response": "plain text"}));
}

#[test]
fn control_request_reports_the_error_field_of_a_non_2xx() {
    let tmp = TempDir::new("product-control-error");
    let body = r#"{"ok":false,"error":"another model is loaded","error_code":"not_current"}"#;
    let (service, _server) = supervisor_replying(&tmp, &reply("409 Conflict", body));

    let error = service
        .control_request("POST", "/unload", &serde_json::Value::Null, TIMEOUT)
        .unwrap_err()
        .to_string();

    assert_eq!(error, "another model is loaded");
}

#[test]
fn control_request_reports_the_json_text_of_a_non_2xx_without_error() {
    // No `error` string: the reply as compact JSON, or as `{"response": <text>}` when it is not
    // JSON at all.
    for (body, expected) in [
        (r#"{"detail": "x", "n": 1}"#, r#"{"detail":"x","n":1}"#),
        (r#"{"error": 5}"#, r#"{"error":5}"#),
        ("boom", r#"{"response":"boom"}"#),
        ("", r#"{"response":""}"#),
    ] {
        let tmp = TempDir::new("product-control-no-error");
        let (service, _server) =
            supervisor_replying(&tmp, &reply("500 Internal Server Error", body));

        let error = service
            .control_request("GET", "/status", &serde_json::Value::Null, TIMEOUT)
            .unwrap_err()
            .to_string();

        assert_eq!(error, expected, "reply body {body:?}");
    }
}

#[test]
fn control_request_accepts_a_reply_above_4_mib() {
    let tmp = TempDir::new("product-control-big");
    let blob = "a".repeat(5 * 1024 * 1024);
    let (service, _server) =
        supervisor_replying(&tmp, &reply("200 OK", &format!(r#"{{"blob":"{blob}"}}"#)));

    let value = service
        .control_request("GET", "/dashboard", &serde_json::Value::Null, TIMEOUT)
        .unwrap();

    assert_eq!(value["blob"].as_str().map(str::len), Some(blob.len()));
}

#[test]
fn control_request_sends_no_body_for_null() {
    let tmp = TempDir::new("product-control-null");
    let (service, server) = supervisor_replying(&tmp, &reply("200 OK", "{}"));

    service
        .control_request("POST", "/unload", &serde_json::Value::Null, TIMEOUT)
        .unwrap();

    let request = request_of(server);
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /unload HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("Content-Length: 0"), "{head}");
    assert_eq!(body, "");
}

#[test]
fn control_request_sends_a_body_as_json() {
    let tmp = TempDir::new("product-control-body");
    let (service, server) = supervisor_replying(&tmp, &reply("200 OK", "{}"));

    service
        .control_request("POST", "/switch", &json!({"model": "m"}), TIMEOUT)
        .unwrap();

    let request = request_of(server);
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /switch HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("Content-Type: application/json"), "{head}");
    assert!(head.contains("Content-Length: 13"), "{head}");
    assert_eq!(body, r#"{"model":"m"}"#);
}

#[test]
fn control_request_sends_only_get_and_post() {
    let tmp = TempDir::new("product-control-method");
    let service = service_on(&tmp, tmp.join("no-such.sock"));

    let error = service
        .control_request("DELETE", "/status", &serde_json::Value::Null, TIMEOUT)
        .unwrap_err()
        .to_string();

    assert_eq!(error, "control request needs GET or POST");
}

#[test]
fn control_request_names_the_transport_failure_when_nothing_listens() {
    let tmp = TempDir::new("product-control-down");
    let socket = tmp.join("no-such.sock");
    let service = service_on(&tmp, socket.clone());

    let error = service
        .control_request("GET", "/status", &serde_json::Value::Null, TIMEOUT)
        .unwrap_err()
        .to_string();

    // The text the shared client gives; the product used to say `connect to supervisor <path>: `.
    assert!(
        error.starts_with(&format!("connect {}: ", socket.display())),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_shutdown_whose_owned_supervisor_cannot_be_stopped_says_so_in_the_result() {
    use super::tests::{adopt_stubborn_supervisor, is_running};
    let tmp = TempDir::new("product-control-shutdown");
    let (socket, _server) = serve_reply(&tmp, &reply("200 OK", r#"{"ok":true}"#));
    let service = service_on(&tmp, socket).with_stop_deadline(Duration::from_millis(300));
    let supervisor = adopt_stubborn_supervisor(&service, &tmp.join("sleeper.pid"));
    let job = service.inner.jobs.create("shutdown", tmp.join("job.log"));

    let (_, message) = service
        .run_action(
            ProductAction::Control {
                command: ControlAction::Shutdown,
            },
            &job,
        )
        .unwrap();

    assert!(
        message.starts_with("Supervisor shutdown requested. Warning: "),
        "{message}"
    );
    assert!(
        message.contains("was killed with its process group"),
        "{message}"
    );
    assert!(!is_running(supervisor));
    assert!(!service.owns_supervisor());
}

// ---- the sample request ---------------------------------------------------------------------

/// A catalog with the one model `primary`, whose default port is `default_port`.
pub(super) fn catalog_with_default_port(tmp: &TempDir, default_port: u64) -> String {
    format!(
        r#"
[settings]
default_model = "primary"
fallback_model = "primary"
default_preset = "balanced"
default_port = {default_port}
model_dir = {models:?}

[[models]]
key = "primary"
file = "primary.gguf"
alias = "primary"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#,
        models = tmp.join("models")
    )
}

/// A service that has read `catalog` and whose supervisor answers its first request with
/// `response`.
fn service_over_catalog(
    tmp: &TempDir,
    catalog: &str,
    response: &[u8],
) -> (ProductService, JoinHandle<Vec<u8>>) {
    let (socket, server) = serve_reply(tmp, response);
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.socket = socket;
    crate::product::storage::ensure_private_layout(&paths).unwrap();
    crate::product::storage::write_private(&paths.catalog, catalog.as_bytes()).unwrap();
    let service = ProductService::open(paths, "unused-control-binary".into()).unwrap();
    (service, server)
}

/// The keyring a sample reads the gateway's key from, as a table of the test's own: the real one
/// is the person's, and a test process is refused it (`credentials::secret_tool`). The key is a
/// synthetic one; the lookups it answers are recorded by the returned fake.
fn keyring_with_a_gateway_key(tmp: &TempDir) -> FakeSecretTool {
    FakeSecretTool::install(tmp, &[(GATEWAY_TOKEN, "ib_test_gateway_key_0001")])
}

/// The port the supervisor reports must be a port. One that no `u16` holds is not trusted, and
/// the sample goes to the catalog's default port instead of wrapping around to another number.
#[test]
fn a_status_port_above_65535_sends_the_sample_to_the_default_port() {
    let tmp = TempDir::new("product-sample-port");
    let _keyring = keyring_with_a_gateway_key(&tmp);
    let backend = crate::testkit::serve_once(vec![crate::testkit::http_ok(
        r#"{"choices":[{"message":{"content":"pong"}}]}"#,
    )]);
    let mut catalog = catalog_with_default_port(&tmp, u64::from(backend.port));
    catalog.push_str("model_ref = \"example-org/Example-GGUF\"\n");
    // 70000 % 65536 is 4464: the number a wrapping conversion would have used.
    let (service, _supervisor) = service_over_catalog(
        &tmp,
        &catalog,
        &reply("200 OK", r#"{"startup":{"state":"ready"},"port":70000}"#),
    );
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let (result, message) = service.sample("primary", "ping", &job).unwrap();

    assert_eq!(result, json!({"model": "primary", "response": "pong"}));
    assert_eq!(message, "Local sample inference completed");
    let requests = backend.requests();
    assert_eq!(requests.len(), 1);
    let request = String::from_utf8_lossy(&requests[0]);
    assert!(
        request.starts_with("POST /v1/chat/completions HTTP/1.1"),
        "{request}"
    );
    let (_, body) = request.split_once("\r\n\r\n").unwrap();
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["model"], "primary");
}

#[test]
fn a_status_port_that_fits_goes_before_the_default_port() {
    let tmp = TempDir::new("product-sample-port");
    let _keyring = keyring_with_a_gateway_key(&tmp);
    let backend = crate::testkit::serve_once(vec![crate::testkit::http_ok(
        r#"{"choices":[{"message":{"content":"pong"}}]}"#,
    )]);
    // The default is a port nobody serves on: the sample must not go there.
    let catalog = catalog_with_default_port(&tmp, u64::from(crate::testkit::reserve_port()));
    let (service, _supervisor) = service_over_catalog(
        &tmp,
        &catalog,
        &reply(
            "200 OK",
            &format!(
                r#"{{"startup":{{"state":"ready"}},"port":{}}}"#,
                backend.port
            ),
        ),
    );
    let job = service.inner.jobs.create("sample", tmp.join("job.log"));

    let (result, _) = service.sample("primary", "ping", &job).unwrap();

    assert_eq!(result["response"], "pong");
    assert_eq!(backend.requests().len(), 1);
}
