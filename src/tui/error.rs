//! Why the terminal UI stopped, a setting could not be saved, or an action it sent failed. The
//! `Display` text of every variant is the message the cockpit showed before its errors were
//! typed (`ib tui` prints it as `error: <text>`, the footer shows the reason of an action);
//! `tui::error::tests` pins each one.
use crate::protocol::error::ClientError;
use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub(crate) enum TuiError {
    // ---- the terminal
    #[error("enable raw mode: {0}")]
    EnableRawMode(#[source] io::Error),
    #[error("enter alternate screen: {0}")]
    EnterAlternateScreen(#[source] io::Error),
    #[error("create terminal: {0}")]
    CreateTerminal(#[source] io::Error),
    #[error("draw tui: {0}")]
    Draw(#[source] io::Error),
    #[error("poll input: {0}")]
    PollInput(#[source] io::Error),
    #[error("read input: {0}")]
    ReadInput(#[source] io::Error),

    // ---- tui.toml
    #[error("no home directory for the settings file")]
    NoSettingsDirectory,
    #[error("{} is not valid TOML ({source})", path.display())]
    InvalidSettings {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error("read {}: {source}", path.display())]
    ReadSettings {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("write settings: {0}")]
    SerializeSettings(#[source] toml::ser::Error),
    #[error("the settings path has no directory")]
    SettingsPathWithoutDirectory,
    #[error("create {}: {source}", path.display())]
    CreateSettingsDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("write {}: {source}", path.display())]
    WriteSettings {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    // ---- an action sent to the daemon
    /// The daemon refused the action or did not answer.
    #[error(transparent)]
    Request(#[from] ClientError),
    #[error("action worker disconnected")]
    ActionWorkerDisconnected,
}

/// A [`TuiError`] whose text is `text`, for a test that needs a failure with given words.
#[cfg(test)]
pub(crate) fn failure_with_text(text: impl Into<String>) -> TuiError {
    TuiError::Request(ClientError::Transport(
        crate::http_lite::HttpError::Connect(text.into()),
    ))
}

/// A [`TuiError`] for a daemon that answered `code` with `body`, as the client reports it.
#[cfg(test)]
pub(crate) fn refusal(code: u16, body: &str) -> TuiError {
    TuiError::Request(ClientError::Status(crate::http_lite::StatusReply {
        code,
        status_line: format!("HTTP/1.1 {code} Test"),
        body: body.to_owned(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_lite::{HttpError, StatusReply};

    #[test]
    fn error_text_is_unchanged() {
        let io = || io::Error::other("denied");
        let path = || PathBuf::from("/home/me/.config/inference-brain/tui.toml");
        let invalid = "[cost".parse::<toml::Table>().unwrap_err();
        let invalid_text = invalid.to_string();
        let write = toml::to_string(&toml::Value::Boolean(true)).unwrap_err();
        let write_text = write.to_string();
        let cases = [
            (
                TuiError::EnableRawMode(io()),
                "enable raw mode: denied".to_owned(),
            ),
            (
                TuiError::EnterAlternateScreen(io()),
                "enter alternate screen: denied".to_owned(),
            ),
            (
                TuiError::CreateTerminal(io()),
                "create terminal: denied".to_owned(),
            ),
            (TuiError::Draw(io()), "draw tui: denied".to_owned()),
            (TuiError::PollInput(io()), "poll input: denied".to_owned()),
            (TuiError::ReadInput(io()), "read input: denied".to_owned()),
            (
                TuiError::NoSettingsDirectory,
                "no home directory for the settings file".to_owned(),
            ),
            (
                TuiError::InvalidSettings {
                    path: path(),
                    source: invalid,
                },
                format!(
                    "/home/me/.config/inference-brain/tui.toml is not valid TOML ({invalid_text})"
                ),
            ),
            (
                TuiError::ReadSettings {
                    path: path(),
                    source: io(),
                },
                "read /home/me/.config/inference-brain/tui.toml: denied".to_owned(),
            ),
            (
                TuiError::SerializeSettings(write),
                format!("write settings: {write_text}"),
            ),
            (
                TuiError::SettingsPathWithoutDirectory,
                "the settings path has no directory".to_owned(),
            ),
            (
                TuiError::CreateSettingsDirectory {
                    path: path(),
                    source: io(),
                },
                "create /home/me/.config/inference-brain/tui.toml: denied".to_owned(),
            ),
            (
                TuiError::WriteSettings {
                    path: path(),
                    source: io(),
                },
                "write /home/me/.config/inference-brain/tui.toml: denied".to_owned(),
            ),
            (
                TuiError::Request(ClientError::Status(StatusReply {
                    code: 409,
                    status_line: "HTTP/1.1 409 Conflict".into(),
                    body: "transition already running".into(),
                })),
                "HTTP 409: transition already running".to_owned(),
            ),
            (
                TuiError::Request(ClientError::Transport(HttpError::Timeout)),
                "request deadline exceeded".to_owned(),
            ),
            (
                TuiError::ActionWorkerDisconnected,
                "action worker disconnected".to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
        assert_eq!(failure_with_text("no space").to_string(), "no space");
        assert_eq!(
            refusal(409, "busy").to_string(),
            "HTTP 409: busy",
            "a refusal reads as the client reports one"
        );
    }
}
