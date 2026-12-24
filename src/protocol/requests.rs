//! The bodies of the control API's mutation routes, parsed once at the edge.
//!
//! The daemon turns a request body into one of these types and the clients build the same
//! types to send, so both ends agree on the keys. The error texts are the ones the daemon has
//! always answered with (`400`, `{"ok":false,"error":"<text>"}`).
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;

/// The preset a switch gets when its body names none.
/// The preset a start asks for when the body names none: the daemon's own default.
pub(crate) const DEFAULT_PRESET: &str = "balanced";
/// The longest holder name a GPU lease takes.
const MAX_HOLDER_BYTES: usize = 64;
/// The longest reason a GPU lease takes.
const MAX_REASON_BYTES: usize = 200;
/// The preset a context probe gets when its body names none.
const DEFAULT_PROBE_PRESET: &str = "balanced";
/// The mode name that carries explicit parameters instead of naming a preset.
pub(crate) const MANUAL_MODE: &str = "manual";

/// An explicit update of the model loading pause.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelLoadingRequest {
    pub paused: bool,
    /// With `paused`: the model that runs is unloaded as well.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unload: bool,
}

impl ModelLoadingRequest {
    /// What the pause of the window and the tray is: nothing loads, and nothing stays loaded.
    pub(crate) const fn pause_and_unload(paused: bool) -> Self {
        Self {
            paused,
            unload: paused,
        }
    }
}

/// Why a request body was refused. The `Display` text is the daemon's answer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RequestError {
    #[error("invalid switch body: {0}")]
    InvalidSwitchBody(#[source] serde_json::Error),
    #[error("switch body needs model")]
    MissingModel,
    #[error("invalid conditional restart body: {0}")]
    InvalidRestartBody(#[source] serde_json::Error),
    #[error("conditional restart requires a non-empty model key")]
    EmptyRestartModel,
    #[error("switch preset must be a string")]
    PresetNotAString,
    /// The offending value, as it was written.
    #[error("invalid switch port: {0}")]
    InvalidPort(Value),
    #[error("invalid lease body: {0}")]
    InvalidLeaseBody(#[source] serde_json::Error),
    #[error("lease body needs a holder name of 1-64 characters")]
    InvalidHolder,
    #[error("lease body needs the holder's pid")]
    InvalidPid,
    #[error("lease reason must be a string of at most 200 characters")]
    InvalidReason,
    #[error("lease_id is required")]
    MissingLeaseId,
    #[error("parse mode body: {0}")]
    InvalidModeBody(#[source] serde_json::Error),
    #[error("mode body needs string field `mode`")]
    MissingMode,
    #[error("preset mode requests must not include manual params")]
    PresetWithParams,
    #[error("preset mode `preserve_thinking` must be boolean")]
    PresetPreserveNotBoolean,
    #[error("manual mode needs object field `params`")]
    ParamsNotObject,
    #[error("switch override must be a boolean")]
    OverrideNotBoolean,
    #[error("invalid JSON: {0}")]
    InvalidProbeBody(#[source] serde_json::Error),
    #[error("context probe request needs model")]
    ProbeNeedsModel,
    #[error("context probe profile must be quick or deep")]
    InvalidProbeProfile,
}

/// Restarts a live catalog key after editing it. The running launch supplies its preset and port.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RestartIfCurrent {
    pub model: String,
    #[serde(
        default,
        rename = "override",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub override_preflight: bool,
}

impl RestartIfCurrent {
    pub(crate) fn parse(body: &str) -> Result<Self, RequestError> {
        let request: Self = serde_json::from_str(body).map_err(RequestError::InvalidRestartBody)?;
        if request.model.trim().is_empty() {
            return Err(RequestError::EmptyRestartModel);
        }
        Ok(request)
    }
}

/// `POST /switch`: `{"model": str, "preset": str?, "port": u16?, "override": bool?}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SwitchRequest {
    pub model: String,
    /// `"balanced"` when the body has none.
    pub preset: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// `"override": true` starts the model although the memory preflight found it cannot fit; a
    /// warning needs no override. Absent is `false`.
    #[serde(rename = "override", skip_serializing_if = "std::ops::Not::not")]
    pub override_preflight: bool,
}

impl SwitchRequest {
    pub(crate) fn parse(body: &str) -> Result<Self, RequestError> {
        let value = serde_json::from_str::<Value>(body).map_err(RequestError::InvalidSwitchBody)?;
        let model = value
            .get("model")
            .and_then(Value::as_str)
            .ok_or(RequestError::MissingModel)?
            .to_string();
        let preset = match value.get("preset") {
            None => DEFAULT_PRESET.to_string(),
            Some(Value::String(preset)) => preset.clone(),
            Some(_) => return Err(RequestError::PresetNotAString),
        };
        let port = match value.get("port") {
            Some(port) => Some(
                port.as_u64()
                    .and_then(|port| u16::try_from(port).ok())
                    .ok_or_else(|| RequestError::InvalidPort(port.clone()))?,
            ),
            None => None,
        };
        let override_preflight = match value.get("override") {
            None => false,
            Some(Value::Bool(allowed)) => *allowed,
            Some(_) => return Err(RequestError::OverrideNotBoolean),
        };
        Ok(Self {
            model,
            preset,
            port,
            override_preflight,
        })
    }

    /// The JSON a client sends: `model`, `preset`, then `port` and `override` when there are.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used once the product service sends typed requests"
        )
    )]
    pub(crate) fn to_body(&self) -> String {
        // Strings and a number: serialization cannot fail.
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// `POST /lease`: `{"holder": str, "pid": int, "reason": str?}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LeaseRequest {
    /// Trimmed, 1 to 64 bytes.
    pub holder: String,
    /// The holder's process; above zero.
    pub pid: u32,
    /// At most 200 bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl LeaseRequest {
    pub(crate) fn parse(body: &str) -> Result<Self, RequestError> {
        let value = serde_json::from_str::<Value>(body).map_err(RequestError::InvalidLeaseBody)?;
        let holder = value
            .get("holder")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|holder| !holder.is_empty() && holder.len() <= MAX_HOLDER_BYTES)
            .ok_or(RequestError::InvalidHolder)?
            .to_string();
        let pid = value
            .get("pid")
            .and_then(Value::as_u64)
            .filter(|pid| *pid > 0)
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or(RequestError::InvalidPid)?;
        let reason = match value.get("reason") {
            None | Some(Value::Null) => None,
            Some(reason) => Some(
                reason
                    .as_str()
                    .filter(|reason| reason.len() <= MAX_REASON_BYTES)
                    .ok_or(RequestError::InvalidReason)?
                    .to_string(),
            ),
        };
        Ok(Self {
            holder,
            pid,
            reason,
        })
    }
}

/// `POST /lease/release`: `{"lease_id": str}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LeaseRelease {
    pub lease_id: String,
}

impl LeaseRelease {
    /// A body that is not JSON, or has no string `lease_id`, is a missing id.
    pub(crate) fn parse(body: &str) -> Result<Self, RequestError> {
        serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|value| value.get("lease_id")?.as_str().map(str::to_owned))
            .map(|lease_id| Self { lease_id })
            .ok_or(RequestError::MissingLeaseId)
    }
}

/// `POST /mode`: a preset by name, or the sampling parameters themselves.
///
/// `{"mode": str, "preserve_thinking": bool?}` names a preset; `{"mode": "manual", "params":
/// {..}}` carries the parameters. The names a preset may take and the keys `params` may hold
/// belong to the runtime-mode tables of the daemon, which checks them; this type only holds the
/// shape of the body.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ModeRequest {
    Preset {
        mode: String,
        /// The thinking-history policy, when the request states one.
        preserve_thinking: Option<bool>,
    },
    Manual {
        params: Map<String, Value>,
    },
}

impl ModeRequest {
    pub(crate) fn parse(body: &str) -> Result<Self, RequestError> {
        let value = serde_json::from_str::<Value>(body).map_err(RequestError::InvalidModeBody)?;
        let mode = value
            .get("mode")
            .and_then(Value::as_str)
            .ok_or(RequestError::MissingMode)?;
        if mode == MANUAL_MODE {
            let params = value
                .get("params")
                .and_then(Value::as_object)
                .ok_or(RequestError::ParamsNotObject)?;
            return Ok(Self::Manual {
                params: params.clone(),
            });
        }
        if value.get("params").is_some() {
            return Err(RequestError::PresetWithParams);
        }
        let preserve_thinking = value
            .get("preserve_thinking")
            .map(|value| {
                value
                    .as_bool()
                    .ok_or(RequestError::PresetPreserveNotBoolean)
            })
            .transpose()?;
        Ok(Self::Preset {
            mode: mode.to_owned(),
            preserve_thinking,
        })
    }
}

impl Serialize for ModeRequest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        /// The keys of both forms, in the order clients have always sent them.
        #[derive(Serialize)]
        struct Body<'a> {
            mode: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            preserve_thinking: Option<bool>,
            #[serde(skip_serializing_if = "Option::is_none")]
            params: Option<&'a Map<String, Value>>,
        }
        match self {
            Self::Preset {
                mode,
                preserve_thinking,
            } => Body {
                mode,
                preserve_thinking: *preserve_thinking,
                params: None,
            },
            Self::Manual { params } => Body {
                mode: MANUAL_MODE,
                preserve_thinking: None,
                params: Some(params),
            },
        }
        .serialize(serializer)
    }
}

/// How thoroughly a context probe searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ProbeProfile {
    /// A few candidate contexts around the estimate.
    Quick,
    /// A search for the largest context that loads.
    Deep,
}

impl ProbeProfile {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Deep => "deep",
        }
    }
}

impl fmt::Display for ProbeProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `POST /context-probe/estimate` and `/context-probe/start`: `{"model": str, "preset": str?,
/// "profile": "quick" | "deep"?}`. A profile that is neither is refused on both routes; the
/// estimate does not use a valid one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeRequest {
    pub model: String,
    /// `"balanced"` when the body has none.
    pub preset: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProbeProfile>,
}

impl ProbeRequest {
    pub(crate) fn parse(body: &str) -> Result<Self, RequestError> {
        let value = serde_json::from_str::<Value>(body).map_err(RequestError::InvalidProbeBody)?;
        let model = value
            .get("model")
            .and_then(Value::as_str)
            .ok_or(RequestError::ProbeNeedsModel)?
            .to_owned();
        let preset = value
            .get("preset")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_PROBE_PRESET)
            .to_owned();
        // A `profile` that is not a string is absent, as the daemon has always read it.
        let profile = match value.get("profile").and_then(Value::as_str) {
            None => None,
            Some("quick") => Some(ProbeProfile::Quick),
            Some("deep") => Some(ProbeProfile::Deep),
            Some(_) => return Err(RequestError::InvalidProbeProfile),
        };
        Ok(Self {
            model,
            preset,
            profile,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditional_restart_requires_a_key_and_only_accepts_a_boolean_override() {
        for invalid in [
            "",
            "{}",
            r#"{"model":"  "}"#,
            r#"{"model":"m","override":"true"}"#,
        ] {
            assert!(RestartIfCurrent::parse(invalid).is_err(), "{invalid}");
        }
        let plain = RestartIfCurrent::parse(r#"{"model":"m"}"#).unwrap();
        assert!(!plain.override_preflight);
        assert_eq!(
            serde_json::to_value(plain).unwrap(),
            serde_json::json!({"model":"m"})
        );
        assert!(
            RestartIfCurrent::parse(r#"{"model":"m","override":true}"#)
                .unwrap()
                .override_preflight
        );
    }

    #[test]
    fn parses_switch_body_with_model_preset_and_port() {
        let request =
            SwitchRequest::parse("{\"model\":\"dense-test\",\"preset\":\"fast\",\"port\":9999}")
                .unwrap();

        assert_eq!(request.model, "dense-test");
        assert_eq!(request.preset, "fast");
        assert_eq!(request.port, Some(9999));
    }

    #[test]
    fn switch_request_defaults_the_preset_to_balanced() {
        let request = SwitchRequest::parse("{\"model\":\"dense-test\"}").unwrap();

        assert_eq!(request.preset, "balanced");
        assert_eq!(request.port, None);
    }

    #[test]
    fn switch_request_rejects_a_missing_model() {
        for body in ["{}", r#"{"preset":"fast"}"#, r#"{"model":7}"#, "[]", "null"] {
            let error = SwitchRequest::parse(body).unwrap_err();
            assert!(
                matches!(error, RequestError::MissingModel),
                "{body}: {error}"
            );
            assert_eq!(error.to_string(), "switch body needs model");
        }
    }

    #[test]
    fn switch_request_rejects_a_non_string_preset() {
        for body in [
            r#"{"model":"m","preset":7}"#,
            r#"{"model":"m","preset":null}"#,
            r#"{"model":"m","preset":["fast"]}"#,
        ] {
            let error = SwitchRequest::parse(body).unwrap_err();
            assert!(matches!(error, RequestError::PresetNotAString), "{body}");
            assert_eq!(error.to_string(), "switch preset must be a string");
        }
    }

    #[test]
    fn switch_request_rejects_a_port_above_u16() {
        for (port, shown) in [
            ("65536", "65536"),
            ("123456", "123456"),
            ("-1", "-1"),
            ("1.5", "1.5"),
            (r#""80""#, r#""80""#),
            ("null", "null"),
        ] {
            let body = format!(r#"{{"model":"m","port":{port}}}"#);
            let error = SwitchRequest::parse(&body).unwrap_err();
            assert_eq!(error.to_string(), format!("invalid switch port: {shown}"));
        }
        assert_eq!(
            SwitchRequest::parse(r#"{"model":"m","port":65535}"#)
                .unwrap()
                .port,
            Some(65535)
        );
    }

    #[test]
    fn parse_switch_body_rejects_malformed_json_and_invalid_port() {
        let malformed = SwitchRequest::parse("{not json").unwrap_err();
        assert!(matches!(malformed, RequestError::InvalidSwitchBody(_)));
        assert!(
            malformed.to_string().starts_with("invalid switch body: "),
            "{malformed}"
        );
        assert!(
            SwitchRequest::parse("{\"model\":\"abc\",\"port\":123456}")
                .unwrap_err()
                .to_string()
                .contains("invalid switch port")
        );
    }

    #[test]
    fn override_must_be_a_boolean() {
        let flag =
            |value: &str| SwitchRequest::parse(&format!(r#"{{"model":"m","override":{value}}}"#));
        assert!(
            !SwitchRequest::parse(r#"{"model":"m"}"#)
                .unwrap()
                .override_preflight
        );
        assert!(flag("true").unwrap().override_preflight);
        assert!(!flag("false").unwrap().override_preflight);
        for shown in ["\"yes\"", "\"true\"", "1", "0", "null", "[]", "{}"] {
            let error = flag(shown).unwrap_err();
            assert!(matches!(error, RequestError::OverrideNotBoolean), "{shown}");
            assert_eq!(error.to_string(), "switch override must be a boolean");
            // The existing JSON error shape, in the status of a bad request.
            assert_eq!(
                crate::control_error::ControlError::request_validation(error).reply(),
                (
                    400,
                    r#"{"ok":false,"error":"switch override must be a boolean"}"#.to_owned()
                ),
                "{shown}"
            );
        }
    }

    #[test]
    fn a_switch_body_ignores_every_key_it_does_not_know() {
        let plain = SwitchRequest::parse(r#"{"model":"m"}"#).unwrap();
        let noisy = SwitchRequest::parse(
            r#"{"model":"m","args":["--flag"],"extra_args":["-c","1"],"overide":true,"x":null}"#,
        )
        .unwrap();
        assert_eq!(noisy, plain);
        assert!(!noisy.override_preflight);
    }

    #[test]
    fn an_override_is_sent_only_when_it_is_set() {
        let request = SwitchRequest::parse(r#"{"model":"m","override":true}"#).unwrap();
        assert_eq!(
            request.to_body(),
            r#"{"model":"m","preset":"balanced","override":true}"#
        );
        assert_eq!(SwitchRequest::parse(&request.to_body()).unwrap(), request);
        let plain = SwitchRequest::parse(r#"{"model":"m","override":false}"#).unwrap();
        assert_eq!(plain.to_body(), r#"{"model":"m","preset":"balanced"}"#);
    }

    #[test]
    fn a_switch_request_serializes_to_the_body_clients_have_always_sent() {
        let request = SwitchRequest {
            model: "weird\"model".into(),
            preset: "balanced".into(),
            port: None,
            override_preflight: false,
        };
        assert_eq!(
            request.to_body(),
            r#"{"model":"weird\"model","preset":"balanced"}"#
        );
        let with_port = SwitchRequest {
            port: Some(8081),
            ..request
        };
        assert_eq!(
            with_port.to_body(),
            r#"{"model":"weird\"model","preset":"balanced","port":8081}"#
        );
        assert_eq!(
            SwitchRequest::parse(&with_port.to_body()).unwrap(),
            with_port
        );
    }

    #[test]
    fn lease_request_enforces_holder_length_pid_and_reason() {
        let ok =
            LeaseRequest::parse(r#"{"holder":"  render  ","pid":42,"reason":"batch"}"#).unwrap();
        assert_eq!(
            ok,
            LeaseRequest {
                holder: "render".into(),
                pid: 42,
                reason: Some("batch".into()),
            }
        );
        let no_reason = LeaseRequest::parse(r#"{"holder":"r","pid":1,"reason":null}"#).unwrap();
        assert_eq!(no_reason.reason, None);

        let long_holder = "h".repeat(65);
        let holder_body = |holder: &str| format!(r#"{{"holder":"{holder}","pid":1}}"#);
        assert!(LeaseRequest::parse(&holder_body(&"h".repeat(64))).is_ok());
        for body in [
            holder_body(&long_holder),
            holder_body(""),
            holder_body("   "),
            r#"{"pid":1}"#.to_string(),
            r#"{"holder":7,"pid":1}"#.to_string(),
        ] {
            let error = LeaseRequest::parse(&body).unwrap_err();
            assert_eq!(
                error.to_string(),
                "lease body needs a holder name of 1-64 characters",
                "{body}"
            );
        }
        for body in [
            r#"{"holder":"r"}"#,
            r#"{"holder":"r","pid":0}"#,
            r#"{"holder":"r","pid":-3}"#,
            r#"{"holder":"r","pid":4294967296}"#,
            r#"{"holder":"r","pid":"7"}"#,
        ] {
            let error = LeaseRequest::parse(body).unwrap_err();
            assert_eq!(
                error.to_string(),
                "lease body needs the holder's pid",
                "{body}"
            );
        }
        let long_reason = format!(r#"{{"holder":"r","pid":1,"reason":"{}"}}"#, "x".repeat(201));
        let fits = format!(r#"{{"holder":"r","pid":1,"reason":"{}"}}"#, "x".repeat(200));
        assert!(LeaseRequest::parse(&fits).is_ok());
        for body in [
            long_reason,
            r#"{"holder":"r","pid":1,"reason":5}"#.to_string(),
        ] {
            let error = LeaseRequest::parse(&body).unwrap_err();
            assert_eq!(
                error.to_string(),
                "lease reason must be a string of at most 200 characters"
            );
        }
        let not_json = LeaseRequest::parse("{oops").unwrap_err();
        assert!(not_json.to_string().starts_with("invalid lease body: "));
    }

    #[test]
    fn lease_release_needs_a_string_lease_id() {
        assert_eq!(
            LeaseRelease::parse(r#"{"lease_id":"abc"}"#)
                .unwrap()
                .lease_id,
            "abc"
        );
        for body in ["", "{}", r#"{"lease_id":5}"#, "{oops", "[]"] {
            let error = LeaseRelease::parse(body).unwrap_err();
            assert_eq!(error.to_string(), "lease_id is required", "{body:?}");
        }
    }
}
