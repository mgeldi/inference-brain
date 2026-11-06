//! Best-effort HTTP shutdown of a native backend before terminating its owned
//! process group. A backend can flush learned state on its normal exit path;
//! failures here never replace or bypass the supervisor's termination/reaping.

use crate::backend_http::post_json;
use crate::backend_kind::capabilities::HttpShutdown;
use crate::http_lite::{HttpError, Limits};
use crate::launch::plan::LaunchPlan;
use crate::units::Port;
use std::time::{Duration, Instant};

/// A shutdown acknowledgement is a few bytes of JSON.
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// Why the backend did not confirm its shutdown.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ShutdownError {
    /// The request failed, or the backend answered with a status other than `200`.
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("invalid native shutdown JSON: {0}")]
    InvalidJson(#[source] serde_json::Error),
    #[error("native shutdown requires string `{field}`")]
    MissingStatus { field: &'static str },
    #[error("native shutdown refused: {status}")]
    Refused { status: String },
}

pub(crate) struct ShutdownReport {
    pub result: Result<String, ShutdownError>,
    pub elapsed: Duration,
}

/// Asks the engine of `plan` to shut itself down, if its capabilities declare a way and the
/// launch opted in (`enabling_option`). `plan` is the plan of the process as it runs, so its
/// command's port is the one the engine listens on: behind the gateway, the physical plan.
pub(crate) fn shutdown_launch(plan: &LaunchPlan) -> Option<ShutdownReport> {
    let shutdown = plan.spec().caps.http_shutdown?;
    if !plan.has_option(shutdown.enabling_option) {
        return None;
    }
    let started = Instant::now();
    Some(ShutdownReport {
        result: request_shutdown(plan.command().port, shutdown),
        elapsed: started.elapsed(),
    })
}

fn request_shutdown(port: Port, shutdown: HttpShutdown) -> Result<String, ShutdownError> {
    let limits = Limits::new(shutdown.timeout, MAX_RESPONSE_BYTES);
    let reply = post_json(port, shutdown.path, b"{}", &limits)?;
    let body = reply.text()?;
    let response: serde_json::Value =
        serde_json::from_str(body).map_err(ShutdownError::InvalidJson)?;
    let status = response
        .get(shutdown.success_field)
        .and_then(serde_json::Value::as_str)
        .ok_or(ShutdownError::MissingStatus {
            field: shutdown.success_field,
        })?;
    if !shutdown.success_values.contains(&status) {
        return Err(ShutdownError::Refused {
            status: status.to_string(),
        });
    }
    Ok(status.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::backends::builds::EngineBuilds;
    use crate::config::parse_config;
    use crate::http_lite::StatusReply;
    use crate::launch::LaunchCommand;
    use crate::launch::plan::LaunchRole;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn error_text_is_unchanged() {
        let invalid = serde_json::from_str::<serde_json::Value>("nope").unwrap_err();
        let invalid_text = invalid.to_string();
        let cases = [
            (
                ShutdownError::Http(HttpError::Timeout),
                "request deadline exceeded".to_owned(),
            ),
            (
                ShutdownError::Http(HttpError::Status(StatusReply {
                    code: 409,
                    status_line: "HTTP/1.1 409 Conflict".into(),
                    body: String::new(),
                })),
                "HTTP/1.1 409 Conflict".to_owned(),
            ),
            (
                ShutdownError::InvalidJson(invalid),
                format!("invalid native shutdown JSON: {invalid_text}"),
            ),
            (
                ShutdownError::MissingStatus { field: "status" },
                "native shutdown requires string `status`".to_owned(),
            ),
            (
                ShutdownError::Refused {
                    status: "busy".into(),
                },
                "native shutdown refused: busy".to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    /// The plan of a launch that is not in any catalog, as a start makes it.
    fn plan_of(command: &LaunchCommand) -> LaunchPlan {
        let config = parse_config(include_str!("../tests/fixtures/catalog.toml")).unwrap();
        LaunchPlan::from_built(
            &config,
            &EngineBuilds::static_only(),
            command.clone(),
            LaunchRole::Primary,
        )
    }

    fn command(backend: BackendKind, port: u16, args: &[&str]) -> LaunchCommand {
        LaunchCommand {
            program: "/nonexistent/test".into(),
            args: args.iter().map(ToString::to_string).collect(),
            env: vec![],
            model_key: "test".into(),
            port: Port::from(port),
            backend,
            backend_label: backend.as_str().into(),
        }
    }

    #[test]
    fn native_shutdown_requires_an_opted_in_owned_launch() {
        for backend in [
            BackendKind::LlamaCpp,
            BackendKind::NInfer,
            BackendKind::Vllm,
            BackendKind::FreeToken,
            BackendKind::Strata,
        ] {
            let mut command = command(backend, 0, &[]);
            assert!(shutdown_launch(&plan_of(&command)).is_none());
            if backend != BackendKind::Strata {
                command
                    .args
                    .extend(["--expert-profile-save".into(), "/tmp/test.experts".into()]);
                assert!(shutdown_launch(&plan_of(&command)).is_none());
            }
        }
    }

    #[test]
    fn shutdown_posts_to_the_backend_port_and_checks_the_enabling_option_on_the_plan() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let backend = listener.local_addr().unwrap().port();
        // Only the logical command names the public port; nothing binds or dials it.
        let public = Port::from(8080);
        let opted_in = command(
            BackendKind::Strata,
            public.get(),
            &[
                "--expert-profile-save",
                "/tmp/test.experts",
                "--port",
                "8081",
            ],
        );
        let server = std::thread::spawn(move || {
            serve_unload(&listener, 200, r#"{"status":"unloaded"}"#, false);
        });

        // The logical command names the public port; the plan of the process names the backend's.
        let physical = plan_of(&opted_in).physical(Port::from(backend));
        let report = shutdown_launch(&physical).expect("the launch opted in");

        assert_eq!(report.result.as_deref().ok(), Some("unloaded"));
        server.join().unwrap();
        // The option is read off the plan's command: the same launch without it asks for nothing.
        let without = command(BackendKind::Strata, backend, &["--port", "8081"]);
        assert!(shutdown_launch(&plan_of(&without).physical(Port::from(backend))).is_none());
    }

    /// Accepts one `POST /unload {}` and answers `code` with `body`, after a pause when
    /// `delayed`.
    fn serve_unload(listener: &TcpListener, code: u16, body: &str, delayed: bool) {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let (request, request_body) = crate::testkit::read_stream_request(&mut socket);
        assert!(request.starts_with("POST /unload "), "{request}");
        assert_eq!(request_body, b"{}");
        if delayed {
            std::thread::sleep(Duration::from_millis(150));
        }
        let _ = write!(
            socket,
            "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
    }

    #[test]
    fn native_shutdown_requires_successful_typed_confirmation_and_has_a_deadline() {
        for (code, body, delayed, expected) in [
            (200, r#"{"status":"unloaded"}"#, false, Some("unloaded")),
            (200, r#"{"status":"not loaded"}"#, false, Some("not loaded")),
            (200, r#"{"status":"busy"}"#, false, None),
            (200, r#"{"status":true}"#, false, None),
            (200, "{}", false, None),
            (200, "invalid JSON", false, None),
            (409, r#"{"status":"busy"}"#, false, None),
            (503, r#"{"error":"stuck engine"}"#, false, None),
            (200, r#"{"status":"unloaded"}"#, true, None),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = std::thread::spawn(move || {
                serve_unload(&listener, code, body, delayed);
            });
            let mut shutdown = BackendKind::Strata.capabilities().http_shutdown.unwrap();
            shutdown.timeout = if delayed {
                Duration::from_millis(25)
            } else {
                Duration::from_secs(1)
            };
            let started = Instant::now();
            let result = request_shutdown(Port::from(port), shutdown);
            assert_eq!(
                result.as_deref().ok(),
                expected,
                "code={code} body={body} result={result:?}"
            );
            assert!(started.elapsed() < Duration::from_secs(2));
            server.join().unwrap();
        }
    }

    /// A backend that never answers the shutdown request ends at the transport's deadline,
    /// and the report carries `HttpError::Timeout`'s text, not a backend-specific rewording.
    #[test]
    fn shutdown_request_reports_a_timeout_as_http_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (_socket, _) = listener.accept().unwrap();
            // the connection stays open and silent until the client has given up
            let _ = held.recv_timeout(Duration::from_secs(5));
        });
        let mut shutdown = BackendKind::Strata.capabilities().http_shutdown.unwrap();
        shutdown.timeout = Duration::from_millis(100);

        let started = Instant::now();
        let error = request_shutdown(Port::from(port), shutdown).unwrap_err();
        release.send(()).unwrap();
        server.join().unwrap();

        assert!(
            matches!(error, ShutdownError::Http(HttpError::Timeout)),
            "{error:?}"
        );
        assert_eq!(error.to_string(), HttpError::Timeout.to_string());
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
