//! The NInfer adapter: the launch command of the `ninfer` server. Its submodules `request_log` and
//! `telemetry` prepare the per-request telemetry file and name it in the launch about to spawn
//! ([`NInferAdapter::prepare_telemetry`]). The knob rows are in `backend_kind/ninfer_knobs.rs`.
//!
//! The model artifact comes first, then the loopback host, the port, the model id,
//! `--max-context` and the KV budget. `--max-context` is the request's, else the preset's, else
//! the row's raw one, else the row's context (a typed row's per-slot context). Legacy `--kv-capacity` is
//! the same chain, then the typed pool, then `auto` or the context, never smaller than the
//! context. Both fit the server's integer (`SERVER_INT_MAX`) or are refused with a typed
//! `LaunchError`, and are removed from every source so that each appears once. The rest of the
//! row is its typed knobs in the order of the spec, then its raw arguments (`passed_on` gives the
//! typed ones as a source of their own). Reserved options (`--host`, `--port`, `--model-id`,
//! `--request-log-jsonl`) and llama.cpp-only options are refused anywhere.
//!
//! The byte-based upstream CLI is rendered by `current`. It defaults the shared KV/state
//! budget to `auto` and takes an explicit size through `--context-capacity`. A numeric
//! token pool cannot be translated to bytes at launch.
//!
//! Start at `build_command`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backends::adapter::{
    EngineAdapter, PassedOn, RenderInput, ResolveInput, SpawnHost, TelemetryPrep, typed_passed_on,
};
use crate::backends::common::{
    ArgPolicy, CommandParts, ReservedMatch, assemble_command, listen_port, resolve_preset,
    served_model_id, validate_compatible_args,
};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, VersionFile, VersionRead};
use crate::config::{Config, ModelConfig};
use crate::launch::argv::filter_options;
use crate::launch::plan::LaunchPlan;
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest, SERVER_INT_MAX};

mod current;
pub(crate) use current::may_place_ple_off_card;
pub(crate) mod request_log;
#[cfg(test)]
mod request_log_reuse_tests;
pub(crate) mod telemetry;

const MAX_CONTEXT_OPTIONS: [&str; 1] = ["--max-context"];
const KV_CAPACITY_OPTIONS: [&str; 1] = ["--kv-capacity"];
const RESERVED_OPTIONS: [&str; 4] = ["--host", "--port", "--model-id", "--request-log-jsonl"];
const LLAMA_ONLY_OPTIONS: [&str; 12] = [
    "-c",
    "--ctx-size",
    "--ctx_size",
    "-b",
    "--batch-size",
    "-ub",
    "--ubatch-size",
    "-t",
    "--threads",
    "-tb",
    "--threads-batch",
    "--alias",
];

const COMPATIBILITY: ArgPolicy = ArgPolicy {
    family: "NInfer",
    reserved: &RESERVED_OPTIONS,
    reserved_match: ReservedMatch::Exact,
    llama_only: &LLAMA_ONLY_OPTIONS,
};

/// `ninfer-serve`, in `bin/` of an install or `build/bin/` of a source build. The source tree
/// states the version (the `project(... VERSION)` of its `CMakeLists.txt`, else the commit of its
/// checkout). The program is never run for it: it reads any first argument but `--help` as the
/// model to serve, so a run to ask would bind its port and start the CUDA runtime. A version no file
/// states is left for the person to fill in.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["ninfer-serve"],
    hosting: Hosting::Native,
    runtime_dir: RuntimeDir::ProgramFolder,
    files: &[
        VersionFile::Package {
            distribution: "ninfer",
        },
        VersionFile::CmakeProject,
        VersionFile::GitCheckout,
    ],
    version: VersionRead::Unread,
};

/// The adapter of `ninfer-serve`.
pub(crate) struct NInferAdapter;

impl EngineAdapter for NInferAdapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::NInfer.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let (row, typed) = input.typed(self.spec())?;
        let resolve = &input.resolve;
        build_command(resolve.config, resolve.request, &row, &typed)
    }

    /// The typed knobs of the row are a source of their own (`Row`), below its raw arguments.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        typed_passed_on(self.spec(), input)
    }

    /// Names the request log of the launch and the stats interval, see `telemetry`.
    fn prepare_telemetry(&self, plan: &mut LaunchPlan, host: &SpawnHost<'_>) -> TelemetryPrep {
        telemetry::prepare_telemetry(plan, host)
    }
}

fn build_command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let preset_args = resolve_preset(config, request)?;
    validate_compatible_args(&COMPATIBILITY, model, preset_args, request)?;

    let context = structured_value(&request.extra_args, "--max-context")?
        .or(structured_value(preset_args, "--max-context")?)
        .or(structured_value(&model.args, "--max-context")?)
        .map(|value| parse_server_positive_int("--max-context", &value))
        .transpose()?
        .unwrap_or(model.context);
    validate_server_positive_int("--max-context", context)?;

    // The row's pool is the raw argument if it has one, else the typed pool: the raw one comes
    // later in the command and counts.
    let explicit_kv = structured_value(&request.extra_args, "--kv-capacity")?
        .or(structured_value(preset_args, "--kv-capacity")?)
        .or(structured_value(&model.args, "--kv-capacity")?)
        .or(structured_value(&typed.args, "--kv-capacity")?);
    let kv_capacity = validate_kv_capacity(explicit_kv.as_deref(), context)?;

    let served_model_id = served_model_id("NInfer", model)?;
    let port = listen_port("NInfer", config, request)?;
    let mut args = vec![
        config
            .settings
            .model_dir
            .join(&model.file)
            .display()
            .to_string(),
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        port.to_string(),
        "--model-id".to_string(),
        served_model_id.to_string(),
        "--max-context".to_string(),
        context.to_string(),
        "--kv-capacity".to_string(),
        kv_capacity,
    ];

    args.extend(filter_structured_options(&typed.args));
    args.extend(filter_structured_options(&model.args));
    args.extend(filter_structured_options(preset_args));
    args.extend(filter_structured_options(&request.extra_args));

    let mut command = assemble_command(
        config,
        model,
        BackendKind::NInfer,
        CommandParts {
            port,
            args,
            env: model.env.clone(),
        },
    )?;
    if current::byte_capacity(&command.program) {
        current::adapt(&mut command.args, explicit_kv.as_deref())?;
    }
    Ok(command)
}

fn structured_value(args: &[String], option: &str) -> Result<Option<String>, LaunchError> {
    let mut value = None;
    let mut index = 0usize;
    while index < args.len() {
        let argument = &args[index];
        if argument == option {
            let candidate = args
                .get(index + 1)
                .filter(|candidate| !candidate.starts_with('-'))
                .ok_or_else(|| LaunchError::NInferOptionNeedsValue {
                    option: option.to_owned(),
                })?;
            value = Some(candidate.clone());
            index += 2;
            continue;
        }
        if let Some(candidate) = argument.strip_prefix(&format!("{option}=")) {
            if candidate.is_empty() {
                return Err(LaunchError::NInferOptionNeedsValue {
                    option: option.to_owned(),
                });
            }
            value = Some(candidate.to_string());
        }
        index += 1;
    }
    Ok(value)
}

fn parse_server_positive_int(option: &str, value: &str) -> Result<u32, LaunchError> {
    let parsed = value
        .parse::<u32>()
        .map_err(|_| LaunchError::NInferOutOfRange {
            option: option.to_owned(),
            value: value.to_owned(),
        })?;
    validate_server_positive_int(option, parsed)?;
    Ok(parsed)
}

fn validate_server_positive_int(option: &str, value: u32) -> Result<(), LaunchError> {
    if value == 0 || value > SERVER_INT_MAX {
        return Err(LaunchError::NInferOutOfRange {
            option: option.to_owned(),
            value: value.to_string(),
        });
    }
    Ok(())
}

fn validate_kv_capacity(value: Option<&str>, context: u32) -> Result<String, LaunchError> {
    let Some(value) = value else {
        return Ok(context.to_string());
    };
    if value == "auto" {
        return Ok(value.to_string());
    }
    let capacity = parse_server_positive_int("--kv-capacity", value)?;
    if capacity < context {
        return Err(LaunchError::NInferKvTooSmall { capacity, context });
    }
    Ok(capacity.to_string())
}

fn filter_structured_options(args: &[String]) -> Vec<String> {
    let without_context = filter_options(args, &MAX_CONTEXT_OPTIONS);
    filter_options(&without_context, &KV_CAPACITY_OPTIONS)
}
