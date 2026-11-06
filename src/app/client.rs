//! Control-socket calls that return parsed JSON bodies.
use crate::app::error::AppError;
use crate::app::menu::HibernationSetting;
use crate::hibernation_policy::HibernationPolicy;
use crate::protocol::client::ControlClient;
use crate::protocol::error::ClientError;
use crate::protocol::models::ModelsDto;
use crate::protocol::status::StatusDto;
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

pub(crate) const READ_TIMEOUT: Duration = crate::protocol::client::READ_TIMEOUT;
/// A lifecycle mutation may wait for a model to stop and its memory to come back.
pub(crate) const MUTATION_TIMEOUT: Duration = Duration::from_secs(180);

/// What the tray shows for a failed call: the daemon's own error text, else the status.
pub(crate) fn message(error: &ClientError) -> String {
    match (error.daemon_message(), error) {
        (Some(message), _) => message,
        (None, ClientError::Status(reply)) => {
            format!("control request failed with HTTP {}", reply.code)
        }
        (None, _) => error.to_string(),
    }
}

impl AppError {
    /// A failed call to the daemon: a refusal with the text the tray shows for it, any other
    /// failure as the client reports it.
    pub(crate) fn daemon(source: ClientError) -> Self {
        if matches!(source, ClientError::Status(_)) {
            Self::Refused {
                message: message(&source),
            }
        } else {
            Self::Daemon(source)
        }
    }
}

#[cfg_attr(
    not(any(all(feature = "tray", unix), all(test, unix))),
    expect(
        dead_code,
        reason = "only the tray menu and the unix tests use it; goes away when the `tray` feature stops being optional"
    )
)]
pub(crate) fn get(socket: &Path, path: &str) -> Result<Value, AppError> {
    ControlClient::new(socket)
        .get(path, READ_TIMEOUT)
        .map_err(AppError::daemon)
}

pub(crate) fn status(socket: &Path) -> Result<StatusDto, AppError> {
    ControlClient::new(socket)
        .status()
        .map_err(AppError::daemon)
}

#[cfg_attr(
    not(all(feature = "tray", unix)),
    expect(
        dead_code,
        reason = "only the tray menu calls it; goes away when the `tray` feature stops being optional"
    )
)]
pub(crate) fn models(socket: &Path) -> Result<ModelsDto, AppError> {
    ControlClient::new(socket)
        .models()
        .map_err(AppError::daemon)
}

pub(crate) fn hibernation_policy(socket: &Path) -> Result<HibernationPolicy, AppError> {
    #[derive(Deserialize)]
    struct Reply {
        policy: HibernationPolicy,
    }
    let reply: Reply = ControlClient::new(socket)
        .get("/hibernation", READ_TIMEOUT)
        .map_err(|error| match error {
            ClientError::Decode { source, .. } => AppError::ReadHibernationSettings(source),
            other => AppError::daemon(other),
        })?;
    reply.policy.validate()?;
    Ok(reply.policy)
}

pub(crate) fn save_hibernation_policy(
    socket: &Path,
    policy: &HibernationPolicy,
) -> Result<(), AppError> {
    policy.validate()?;
    ControlClient::new(socket)
        .post_text("/hibernation", policy, MUTATION_TIMEOUT)
        .map(|_| ())
        .map_err(AppError::daemon)
}

#[cfg_attr(
    not(any(all(feature = "tray", unix), all(test, unix))),
    expect(
        dead_code,
        reason = "only the tray menu and the unix tests use it; goes away when the `tray` feature stops being optional"
    )
)]
pub(crate) fn update_hibernation_policy(
    socket: &Path,
    setting: &HibernationSetting,
) -> Result<(), AppError> {
    let mut policy = hibernation_policy(socket)?;
    match *setting {
        HibernationSetting::Enabled(value) => policy.enabled = value,
        HibernationSetting::IdleMinutes(value) => policy.idle_minutes = value,
        HibernationSetting::MaxContexts(value) => policy.max_contexts = value,
        HibernationSetting::MaxCacheBytes(value) => policy.max_cache_bytes = value,
        HibernationSetting::UnsupportedBackend(value) => policy.unsupported_backend = value,
    }
    save_hibernation_policy(socket, &policy)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::http_lite::StatusReply;
    use crate::testkit::TempDir;
    use std::io::Read;

    /// The first request: read the policy; the daemon answers with `policy`.
    fn answer_get(stream: &mut impl std::io::Write, request: &str, policy: &HibernationPolicy) {
        assert!(request.starts_with("GET /hibernation HTTP/1.1\r\n"));
        let body = serde_json::json!({"policy":policy,"state":"sleeping"}).to_string();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }

    /// The second request: write the policy; it must be `expected`.
    fn answer_post(stream: &mut impl std::io::Write, request: &str, expected: &HibernationPolicy) {
        assert!(request.starts_with("POST /hibernation HTTP/1.1\r\n"));
        let (_, body) = request.split_once("\r\n\r\n").unwrap();
        assert_eq!(
            &serde_json::from_str::<HibernationPolicy>(body).unwrap(),
            expected
        );
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}")
            .unwrap();
    }

    /// Serves the two requests of a settings change: the read of the policy (`current`), then
    /// the write, which must carry `expected`.
    fn serve_policy(
        listener: &crate::platform::ipc::UnixListener,
        current: &HibernationPolicy,
        expected: &HibernationPolicy,
    ) {
        for index in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            stream.read_to_string(&mut request).unwrap();
            if index == 0 {
                answer_get(&mut stream, &request, current);
            } else {
                answer_post(&mut stream, &request, expected);
            }
        }
    }

    #[test]
    fn changing_one_tray_setting_uses_latest_policy_and_preserves_other_custom_values() {
        use crate::platform::ipc::UnixListener;
        let temp = TempDir::new("app-policy-client");
        let socket = temp.join("control.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let current = HibernationPolicy {
            idle_minutes: 37,
            max_contexts: 11,
            max_cache_bytes: 123456789,
            ..HibernationPolicy::default()
        };
        let expected = HibernationPolicy {
            enabled: true,
            ..current
        };
        let server = std::thread::spawn(move || serve_policy(&listener, &current, &expected));
        update_hibernation_policy(&socket, &HibernationSetting::Enabled(true)).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn invalid_policy_is_rejected_before_opening_the_control_socket() {
        let policy = HibernationPolicy {
            max_contexts: 0,
            ..HibernationPolicy::default()
        };
        let error = save_hibernation_policy(Path::new("/no-such-inference-test-socket"), &policy)
            .unwrap_err();
        assert!(error.to_string().contains("Saved conversations"), "{error}");
    }

    /// What the tray makes of a `200` reply carrying `body`, for `call` on the socket the daemon
    /// listens on.
    fn answered<T>(body: &str, call: impl FnOnce(&Path) -> T) -> T {
        let dir = TempDir::new("app-reply");
        let (socket, server) =
            crate::http_lite::fake_daemon_tests::serve_reply(&dir, &crate::testkit::http_ok(body));
        let result = call(&socket);
        server.join().unwrap();
        result
    }

    #[test]
    fn a_2xx_reply_that_is_not_json_fails_the_call_with_the_decode_text() {
        let error = answered("plain text", |socket| get(socket, "/dashboard")).unwrap_err();

        assert!(
            matches!(error, AppError::Daemon(ClientError::Decode { .. })),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "decode the reply of /dashboard: expected value at line 1 column 1"
        );
        let status = answered("plain text", status).unwrap_err();
        assert_eq!(
            status.to_string(),
            "decode the reply of /status: expected value at line 1 column 1"
        );
    }

    #[test]
    fn a_policy_reply_without_the_policy_names_the_missing_field() {
        let error = answered(r#"{"state":"sleeping"}"#, hibernation_policy).unwrap_err();

        assert!(
            matches!(error, AppError::ReadHibernationSettings(_)),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "read hibernation settings: missing field `policy` at line 1 column 20"
        );
    }

    #[test]
    fn a_policy_reply_that_is_not_a_policy_is_a_settings_failure_not_a_daemon_one() {
        for (body, text) in [
            (
                r#"{"policy":null}"#,
                "read hibernation settings: invalid type: null, expected struct HibernationPolicy at line 1 column 14",
            ),
            (
                "plain text",
                "read hibernation settings: expected value at line 1 column 1",
            ),
        ] {
            let error = answered(body, hibernation_policy).unwrap_err();

            assert!(
                matches!(error, AppError::ReadHibernationSettings(_)),
                "{body}: {error:?}"
            );
            assert_eq!(error.to_string(), text, "{body}");
        }
    }

    #[test]
    fn error_bodies_become_err_with_the_message() {
        let refusal = ClientError::Status(StatusReply {
            code: 409,
            body: r#"{"ok":false,"error":"GPU is lent to x"}"#.to_string(),
            status_line: "HTTP/1.1 409 Conflict".to_string(),
        });

        assert_eq!(message(&refusal), "GPU is lent to x");
    }

    #[test]
    fn a_refusal_without_error_json_names_the_status() {
        for body in ["garbage", "", "{}", r#"{"error":5}"#] {
            let refusal = ClientError::Status(StatusReply {
                code: 409,
                body: body.to_string(),
                status_line: "HTTP/1.1 409 Conflict".to_string(),
            });
            assert_eq!(
                message(&refusal),
                "control request failed with HTTP 409",
                "{body:?}"
            );
        }
        let transport = ClientError::Transport(crate::http_lite::HttpError::Timeout);
        assert_eq!(message(&transport), "request deadline exceeded");
    }
}
