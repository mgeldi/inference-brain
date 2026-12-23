//! The Qwen4 native pack, its CPU lookup table and the Strata shape component it runs on.
//!
//! The engine of the component no longer reads a `.strata` tier itself: since Strata 0.2.32 a tier
//! is converted once for the main engine and started with that engine's own arguments. The
//! conversion lives beside the pack in `main/<tier>/` (`product::service::strata_qwen4_main`
//! makes it); this module hands the adapter the folder and the tier, and refuses a start whose
//! conversion is not there.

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

pub(crate) const DIRECTORY: &str = "q4-lite-0.1.93";
/// The name Strata's own updater keeps this engine under.
pub(crate) const SHAPE: &str = "q4_lite";
pub(crate) use crate::model_file::strata_qwen4::{
    MTP_FILE, build_of, local_pack, main_pack, pin, whole_pack,
};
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

/// The component a start from the runtime folder `root` runs.
pub(crate) fn component(root: &Path) -> PathBuf {
    super::strata_component::installed(root, (DIRECTORY, SHAPE), program)
}

/// The picture reader of the component directory `component`.
pub(crate) fn reader(component: &Path) -> PathBuf {
    component.join(format!("strata-vision{}", std::env::consts::EXE_SUFFIX))
}

pub(crate) fn table_from_args(pack: &Path, args: &[String]) -> PathBuf {
    if let Some(selected) = crate::launch::argv::last_option_value(args, &["--ple-file"]) {
        return folder_of(pack).join(selected);
    }
    ple(pack)
}

/// The folder a pack and its conversion live in.
pub(crate) fn folder_of(pack: &Path) -> PathBuf {
    pack.parent().unwrap_or_else(|| Path::new("")).to_path_buf()
}

/// The folder the Control keeps a pack's conversion in, as `main/<tier>`: the pack's own folder for
/// a released name, and a folder of its own for every other pack of the tier (a v3 or an edited
/// one), which would otherwise replace the released pack's conversion.
pub(crate) fn conversions(pack: &Path) -> PathBuf {
    match pack.file_stem() {
        Some(stem) if !crate::model_file::strata_qwen4::released_name(pack) => {
            let mut own = stem.to_os_string();
            own.push(".converted");
            pack.with_file_name(own)
        }
        _ => folder_of(pack),
    }
}

/// Where the installed Control converts a tier for the main engine: `main/<tier>`.
pub(crate) fn main_dir(pack: &Path, build: &str) -> PathBuf {
    conversions(pack).join("main").join(build.to_lowercase())
}

/// Whether the tier's conversion for the main engine is whole: its dense GGUF, the engine pack
/// with its tokenizer, and the expert profile the start reads.
pub(crate) fn main_ready(pack: &Path, build: &str) -> bool {
    let dir = main_dir(pack, build);
    [
        format!("{build}.gguf"),
        "profile.bin".to_owned(),
        "pack/native_experts.txt".to_owned(),
        "pack/tokenizer/vocab.json".to_owned(),
    ]
    .iter()
    .all(|member| dir.join(member).is_file())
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
    let component = component(launch.root);
    let mut args = vec!["-c".into(), ENTRYPOINT.into()];
    push_path_options(
        &mut args,
        [
            ("--runtime-dir", launch.root.to_owned()),
            ("--server-script", launch.root.join("serve/server.py")),
            // The artifact the launch is for: what the artifact check reads as the model. The
            // adapter itself takes the conversion of this file, not the file.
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
        let build =
            build_of(&file).ok_or_else(|| LaunchError::StrataQwen4Tier { pack: file.clone() })?;
        native_paths(&mut args, &component, &file, &model.args, build)?;
        MAX_CONTEXT
    };
    push_server_identity(&mut args, &launch, model.context);
    let policy = policy(model, typed, resolve_preset(config, request)?, request)?;
    args.extend(super::strata_vision::reader_args(
        config,
        model,
        &policy,
        Some(&reader(&component)),
    )?);
    args.extend(policy);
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

/// The main engine's own files of a tier: it reads the conversion beside the pack, never the
/// `.strata` file. A conversion that is not whole is refused here, before anything is stopped.
fn native_paths(
    args: &mut Vec<String>,
    component: &Path,
    file: &Path,
    row: &[String],
    build: &str,
) -> Result<(), LaunchError> {
    let dir = main_dir(file, build);
    if !main_ready(file, build) {
        return Err(LaunchError::StrataQwen4NotConverted {
            pack: file.to_path_buf(),
            dir,
        });
    }
    push_path_options(
        args,
        [
            ("--engine-exe", program(component)),
            ("--models-folder", conversions(file)),
            ("--ple-gguf", table_from_args(file, row)),
        ],
    );
    args.extend(["--build".into(), build.to_owned()]);
    Ok(())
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
                    | "--vision"
                    | "--image-max-tokens"
                    | "--vram-reserve-mib"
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
