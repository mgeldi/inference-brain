//! The control-socket client commands: `ib switch`, `ib mode` and the plain requests.
use super::error::CliError;
use crate::args::{take_flag, take_option};
use crate::protocol::client::{ControlClient, MUTATION_TIMEOUT, READ_TIMEOUT};
use crate::protocol::error::ClientError;
use crate::protocol::requests::{MANUAL_MODE, ModeRequest, SwitchRequest};
use std::path::PathBuf;

pub(super) fn client_switch(socket: PathBuf, mut args: Vec<String>) -> Result<(), CliError> {
    let preset = take_option(&mut args, "--preset")?.unwrap_or_else(|| "balanced".to_string());
    let port = take_option(&mut args, "--port")?
        .map(|port| {
            port.parse::<u16>()
                .map_err(|_| CliError::InvalidPort { port })
        })
        .transpose()?;
    // Starts a model the memory preflight refused (`409`); the TUI has no such control yet.
    let override_preflight = take_flag(&mut args, "--override");
    if args.is_empty() {
        return Err(CliError::NeedsModel { command: "switch" });
    }
    let request = SwitchRequest {
        model: args.remove(0),
        preset,
        port,
        override_preflight,
    };
    let reply = ControlClient::new(socket).post_text("/switch", &request, MUTATION_TIMEOUT);
    print_reply(reply)
}

pub(super) fn client_mode(socket: PathBuf, args: Vec<String>) -> Result<(), CliError> {
    let request = mode_request_from_args(args)?;
    let reply = ControlClient::new(socket).post_text("/mode", &request, MUTATION_TIMEOUT);
    print_reply(reply)
}

pub(super) fn mode_request_from_args(mut args: Vec<String>) -> Result<ModeRequest, CliError> {
    if args.is_empty() {
        return Err(CliError::ModeNeeded);
    }
    let mode = args.remove(0);
    if mode != MANUAL_MODE {
        if args.is_empty() {
            return Ok(ModeRequest::Preset {
                mode,
                preserve_thinking: None,
            });
        }
        if args.len() != 2 || args[0] != "--preserve-thinking" {
            return Err(CliError::PresetModeOptions);
        }
        let preserve = args[1]
            .parse::<bool>()
            .map_err(|_| CliError::PreserveThinkingValue)?;
        return Ok(ModeRequest::Preset {
            mode,
            preserve_thinking: Some(preserve),
        });
    }
    let mut params = serde_json::Map::new();
    while !args.is_empty() {
        let flag = args.remove(0);
        if args.is_empty() {
            return Err(CliError::ManualOptionNeedsValue { flag });
        }
        let value = args.remove(0);
        let (field, value) = manual_mode_field(&flag, &value)?;
        params.insert(field.to_string(), value);
    }
    if params.is_empty() {
        return Err(CliError::ManualModeEmpty);
    }
    Ok(ModeRequest::Manual { params })
}

fn manual_mode_field(
    flag: &str,
    value: &str,
) -> Result<(&'static str, serde_json::Value), CliError> {
    let numeric = |field: &'static str| -> Result<(&'static str, serde_json::Value), CliError> {
        let number = value.parse::<f64>().map_err(|_| CliError::NeedsNumber {
            flag: flag.to_owned(),
        })?;
        Ok((field, serde_json::json!(number)))
    };
    let unsigned = |field: &'static str| -> Result<(&'static str, serde_json::Value), CliError> {
        let number = value.parse::<u64>().map_err(|_| CliError::NeedsUnsigned {
            flag: flag.to_owned(),
        })?;
        Ok((field, serde_json::json!(number)))
    };
    match flag {
        "--temp" | "--temperature" => numeric("temperature"),
        "--top-p" => numeric("top_p"),
        "--top-k" => unsigned("top_k"),
        "--min-p" => numeric("min_p"),
        "--repeat-penalty" => numeric("repeat_penalty"),
        "--presence-penalty" => numeric("presence_penalty"),
        "--frequency-penalty" => numeric("frequency_penalty"),
        "--dry-multiplier" => numeric("dry_multiplier"),
        "--mirostat" => unsigned("mirostat"),
        "--reasoning" => {
            if value != "on" && value != "off" {
                return Err(CliError::ReasoningValue);
            }
            Ok(("reasoning", serde_json::json!(value)))
        }
        "--reasoning-effort" => {
            if !matches!(value, "low" | "medium" | "xhigh") {
                return Err(CliError::ReasoningEffortValue);
            }
            Ok(("reasoning_effort", serde_json::json!(value)))
        }
        "--preserve-thinking" => {
            let preserve = value
                .parse::<bool>()
                .map_err(|_| CliError::PreserveThinkingValue)?;
            Ok(("preserve_thinking", serde_json::json!(preserve)))
        }
        _ => Err(CliError::UnsupportedManualOption {
            flag: flag.to_owned(),
        }),
    }
}

/// `GET path` as `ib status` and its siblings send it.
pub(super) fn client_get(socket: PathBuf, path: &str) -> Result<(), CliError> {
    print_reply(ControlClient::new(socket).get_text(path, READ_TIMEOUT))
}

/// `POST path` without a body, as `ib stop` and its siblings send it.
pub(super) fn client_post(socket: PathBuf, path: &str) -> Result<(), CliError> {
    print_reply(ControlClient::new(socket).post_empty_text(path, MUTATION_TIMEOUT))
}

/// Prints the daemon's answer; a refusal is an error that carries its body, as the daemon sent it.
fn print_reply(reply: Result<String, ClientError>) -> Result<(), CliError> {
    let body = reply.map_err(CliError::reply)?;
    println!("{body}");
    Ok(())
}
