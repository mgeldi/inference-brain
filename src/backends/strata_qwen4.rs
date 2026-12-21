//! The Qwen4 native pack, its CPU lookup table and the Strata shape component it runs on.

use super::common::{
    CommandParts, assemble_command, parse_policy, push_path_options, push_server_identity,
    resolve_preset, strata_env, strata_launch, typed_launch_sources,
};
use crate::backend_kind::BackendKind;
use crate::config::{Config, ModelConfig};
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) const DIRECTORY: &str = "q4-lite-0.1.84";
pub(crate) use crate::model_file::strata_qwen4::{MTP_FILE, local_pack, local_pin, main_pack, pin};
pub(crate) const MAX_CONTEXT: u32 = 524_288;
const FAMILY: &str = "Strata Qwen4";
const ENTRYPOINT: &str = concat!(
    "__name__ = 'inference_strata_qwen4'\n",
    include_str!("strata_adapter.py"),
    "\n",
    include_str!("strata_qwen4_adapter.py")
);

pub(crate) const GGUF_FLAG: &str = "--qwen4-gguf";
pub(crate) fn gguf_row(args: &[String]) -> bool {
    crate::launch::argv::has_option(args, GGUF_FLAG)
}
/// The engine of the Qwen4 shape component, as its package names it. Strata 0.2.34 removed the
/// separate `strata-q4-lite` engine from every package: the archives kept their name and ship
/// the main engine under this one, which the native pack and the GGUF route both run.
pub(crate) const ENGINE: &str = "strata";

/// The engine of the component directory `component`, the file the launcher passes as
/// `--engine-exe`.
pub(crate) fn program(component: &Path) -> PathBuf {
    component.join(format!("{ENGINE}{}", std::env::consts::EXE_SUFFIX))
}

pub(crate) fn table_from_args(pack: &Path, args: &[String]) -> PathBuf {
    if let Some(selected) = crate::launch::argv::last_option_value(args, &["--ple-file"]) {
        return pack
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join(selected);
    }
    ple(pack)
}

pub(crate) fn ple(pack: &Path) -> PathBuf {
    let high = pack.with_file_name("Qwen4-35B-A3B-PLE-Q8_0.gguf");
    if high.is_file() {
        high
    } else {
        pack.with_file_name("Qwen4-35B-A3B-PLE-Q4.gguf")
    }
}

pub(super) fn command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let launch = strata_launch(FAMILY, config, model, request)?;
    let file = config.settings.model_dir.join(&model.file);
    let component = launch.root.join(DIRECTORY);
    let mut args = vec!["-c".into(), ENTRYPOINT.into()];
    push_path_options(
        &mut args,
        [
            ("--runtime-dir", launch.root.to_owned()),
            ("--server-script", launch.root.join("serve/server.py")),
            ("--model", file.clone()),
        ],
    );
    let gguf = crate::launch::argv::last_option_value(&model.args, &[GGUF_FLAG]);
    let limit = if let Some(work) = gguf {
        gguf_paths(&mut args, &component, &file, Path::new(&work))?;
        if config.prompt_cache_enabled(model) {
            push_path_options(
                &mut args,
                [("--slot-save-path", config.settings.prompt_cache_dir.clone())],
            );
        }
        1_048_576
    } else {
        native_paths(&mut args, &component, &file, &model.args);
        MAX_CONTEXT
    };
    push_server_identity(&mut args, &launch, model.context);
    args.extend(policy(
        model,
        typed,
        resolve_preset(config, request)?,
        request,
    )?);
    if model.context > limit {
        return Err(LaunchError::InvalidOptionValue {
            family: FAMILY,
            name: "--max-context".into(),
            value: model.context.to_string(),
        });
    }
    assemble_command(
        config,
        model,
        BackendKind::Strata,
        CommandParts {
            port: launch.port,
            args,
            env: strata_env(model).into_iter().collect(),
        },
    )
}

fn native_paths(args: &mut Vec<String>, component: &Path, file: &Path, row: &[String]) {
    push_path_options(
        args,
        [
            ("--engine-exe", program(component)),
            ("--tokenizer", component.join("tokenizer")),
            ("--ple-gguf", table_from_args(file, row)),
        ],
    );
    let mtp = file.with_file_name(MTP_FILE);
    if mtp.is_file() {
        push_path_options(args, [("--qwen4-mtp", mtp)]);
    }
}

fn gguf_paths(
    args: &mut Vec<String>,
    component: &Path,
    first: &Path,
    work: &Path,
) -> Result<(), LaunchError> {
    let shards = crate::backend_kind::artifacts::artifact_files(first);
    let [one, ple] = shards.as_slice() else {
        return Err(LaunchError::StrataQwen4Layout);
    };
    if one != first || !work.is_absolute() {
        return Err(LaunchError::StrataQwen4Layout);
    }
    push_path_options(
        args,
        [
            ("--engine-exe", program(component)),
            ("--pack", work.join("pack")),
            ("--tokenizer", work.join("pack/tokenizer")),
            ("--ple-gguf", ple.clone()),
            ("--qwen4-trunk", work.join("trunk.gguf")),
            ("--expert-profile", work.join("expert-profile.bin")),
        ],
    );
    Ok(())
}

fn policy(
    model: &ModelConfig,
    typed: &TypedRow,
    preset: &[String],
    request: &LaunchRequest,
) -> Result<Vec<String>, LaunchError> {
    let mut args = Vec::new();
    let row = crate::launch::argv::filter_options(&model.args, &["--ple-file", GGUF_FLAG]);
    for (origin, source) in typed_launch_sources((&typed.args, &row), preset, request) {
        let mut values = BTreeMap::new();
        let flags = parse_policy(
            BackendKind::Strata.spec(),
            origin,
            source,
            &mut values,
            model.context,
        )?;
        for name in flags.into_iter().chain(values.keys().copied()) {
            if !matches!(
                name,
                "--temperature"
                    | "--top-p"
                    | "--top-k"
                    | "--default-max-tokens"
                    | "--reasoning-effort"
                    | "--batch"
                    | "--slots"
            ) {
                return Err(LaunchError::UnsupportedOption {
                    family: FAMILY,
                    origin,
                    name: name.into(),
                });
            }
        }
        for (name, value) in values {
            if (matches!(name, "--batch" | "--slots") && !matches!(value, "0" | "1"))
                || (name == "--reasoning-effort" && value == "medium")
            {
                return Err(LaunchError::InvalidOptionValue {
                    family: FAMILY,
                    name: name.into(),
                    value: value.into(),
                });
            }
        }
        args.extend_from_slice(source);
    }
    Ok(args)
}
