//! The fixed requests and reads of the terminal UI against the control socket: the switch and
//! mode requests, the context-probe requests (the model with the TUI's one preset), and the
//! reads of the dashboard's routes. Background polls use `poll_client`, whose requests carry the `tui-poll`
//! tag, which the daemon keeps out of its request history.

use super::{Fetch, TUI_MODEL_PRESET, TUI_POLL_CLIENT};
use crate::protocol::client::{ControlClient, READ_TIMEOUT};
use crate::protocol::requests::{ModeRequest, ProbeProfile, ProbeRequest, SwitchRequest};
use serde::de::DeserializeOwned;
use std::path::Path;

/// The switch the TUI asks for: the model with the fixed internal preset.
pub(super) fn tui_switch_request(model: &str) -> SwitchRequest {
    SwitchRequest {
        model: model.to_string(),
        preset: TUI_MODEL_PRESET.to_string(),
        port: None,
        override_preflight: false,
    }
}

/// The same switch with the memory preflight's override, which only the answer `y` to the
/// cockpit's "Start anyway?" question sends.
pub(super) fn tui_switch_anyway_request(model: &str) -> SwitchRequest {
    SwitchRequest {
        override_preflight: true,
        ..tui_switch_request(model)
    }
}

/// The runtime-mode change the TUI asks for: a preset, always with the history policy stated.
pub(super) fn tui_mode_request(mode: &str, preserve_thinking: bool) -> ModeRequest {
    ModeRequest::Preset {
        mode: mode.to_string(),
        preserve_thinking: Some(preserve_thinking),
    }
}

pub(super) fn tui_context_probe_estimate_request(model: &str) -> ProbeRequest {
    ProbeRequest {
        model: model.to_string(),
        preset: TUI_MODEL_PRESET.to_string(),
        profile: None,
    }
}

pub(super) fn tui_context_probe_start_request(model: &str, profile: ProbeProfile) -> ProbeRequest {
    ProbeRequest {
        profile: Some(profile),
        ..tui_context_probe_estimate_request(model)
    }
}

/// The client of a background poll: the daemon keeps requests marked `tui-poll` out of its
/// request history.
pub(super) fn poll_client(socket: &Path) -> ControlClient {
    ControlClient::new(socket).with_client_tag(TUI_POLL_CLIENT)
}

/// One of the daemon's routes, read as the part of the dashboard it feeds.
pub(super) fn fetch_component<T: DeserializeOwned>(socket: &Path, path: &str) -> Fetch<T> {
    Fetch::from_reply(poll_client(socket).get_text(path, READ_TIMEOUT))
}

/// A route's body as text, or `error: ` and why there is none.
pub(super) fn fetch_json(socket: &Path, path: &str) -> String {
    match poll_client(socket).get_text(path, READ_TIMEOUT) {
        Ok(body) => body,
        Err(error) => format!("error: {error}"),
    }
}
