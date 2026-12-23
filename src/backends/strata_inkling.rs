//! The released Inkling 2 Mini model files and the native Strata component that runs them.

use crate::backend_kind::BackendKind;
use crate::backends::common::{
    CommandParts, assemble_command, parse_policy, push_path_options, push_server_identity,
    resolve_preset, strata_env, strata_launch, typed_launch_sources,
};
use crate::config::{Config, ModelConfig};
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// This marker belongs to a prepared model row. It selects the Inkling CLI instead of the Qwen pack CLI.
pub(crate) const FLAG: &str = "--inkling";
pub(crate) const TOKENIZER: &str = "--inkling-tokenizer";
pub(crate) const DIRECTORY: &str = "inkling-0.1.83";

/// Load the shared server lifecycle as a module, then run the Inkling configuration with it.
/// Qwen keeps the original standalone entrypoint so its hibernation and profiling keys stay valid.
const ENTRYPOINT: &str = concat!(
    "__name__ = 'inference_strata_inkling'\n",
    include_str!("strata_adapter.py"),
    "\n",
    include_str!("strata_inkling_adapter.py")
);

pub(crate) fn program(directory: &Path) -> PathBuf {
    directory.join(format!("strata-inkling{}", std::env::consts::EXE_SUFFIX))
}

/// The five weight files in Control 0.1.70's inkling_family.py release table, shared with
/// the UI. A drafter/vision shard, an unlisted quant or the larger Inkling 2 Small is absent.
pub(crate) fn pin(path: &Path) -> Option<(u64, &'static str)> {
    let name = path.file_name()?.to_str()?;
    include_str!("../../assets/strata-inkling-models.txt")
        .lines()
        .find_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            fields.next()?.eq_ignore_ascii_case(name).then_some(())?;
            Some((fields.next()?.parse().ok()?, fields.next()?))
        })
}

/// Whether the file is one of the released ones by its name and its size.
pub(crate) fn released(path: &Path) -> bool {
    pin(path).is_some_and(|(bytes, _)| path.metadata().is_ok_and(|file| file.len() == bytes))
}

pub(crate) fn main_pack(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("strata"))
        && pin(path).is_some()
}

pub(crate) fn row(args: &[String]) -> bool {
    args.iter().any(|arg| arg == FLAG)
}

/// The shape engine reads its weights directly and uses its own native CLI and tokenizer.
pub(super) fn command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let file = config.settings.model_dir.join(&model.file);
    if pin(&file).is_none() {
        return Err(LaunchError::StrataInklingFile { path: file });
    }
    let launch = strata_launch("Strata Inkling", config, model, request)?;
    let root = launch.root;
    let component = root.join(DIRECTORY);
    let mut args = vec!["-c".into(), ENTRYPOINT.into()];
    push_path_options(
        &mut args,
        [
            ("--runtime-dir", root.to_owned()),
            ("--server-script", root.join("serve/server.py")),
            ("--engine-exe", program(&component)),
            ("--model", config.settings.model_dir.join(&model.file)),
            (
                "--tokenizer",
                crate::launch::argv::last_option_value(&model.args, &[TOKENIZER])
                    .map_or_else(|| component.join("tokenizer"), PathBuf::from),
            ),
        ],
    );
    push_server_identity(&mut args, &launch, model.context);
    let preset = resolve_preset(config, request)?;
    args.extend(policy(model, typed, preset, request)?);
    if config.prompt_cache_enabled(model) {
        args.extend([
            "--slot-save-path".into(),
            config.settings.prompt_cache_dir.display().to_string(),
        ]);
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

fn policy(
    model: &ModelConfig,
    typed: &TypedRow,
    preset: &[String],
    request: &LaunchRequest,
) -> Result<Vec<String>, LaunchError> {
    let mut args = Vec::new();
    let filtered = crate::launch::argv::filter_options(&model.args, &[TOKENIZER]);
    let row_args: Vec<_> = filtered
        .iter()
        .filter(|arg| *arg != FLAG)
        .cloned()
        .collect();
    for (origin, source) in typed_launch_sources((&typed.args, &row_args), preset, request) {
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
                "--reasoning-effort"
                    | "--default-max-tokens"
                    | "--batch"
                    | "--slots"
                    | "--temperature"
                    | "--top-p"
                    | "--top-k"
            ) {
                return Err(LaunchError::UnsupportedOption {
                    family: "Strata Inkling",
                    origin,
                    name: name.into(),
                });
            }
        }
        args.extend_from_slice(source);
    }
    Ok(args)
}
