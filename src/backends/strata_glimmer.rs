//! Muse Glimmer 1.5 on Strata: the `strata-glimmer` shape engine beside the main one. It reads any
//! Muse GGUF as it is (the released files and edited ones alike), its own picture projector and a
//! DFlash draft model that lies beside the weights. Only the tokenizer is made from the file, by the
//! engine itself (`product::service::strata_glimmer`); the row names that folder with [`TOKENIZER`],
//! which is also what marks a row as one of this engine.

use super::common::{
    CommandParts, assemble_command, parse_policy, push_path_options, push_server_identity,
    resolve_preset, strata_env, strata_launch, typed_launch_sources,
};
use crate::backend_kind::BackendKind;
use crate::config::{Config, ModelConfig};
use crate::launch::argv::{filter_options, last_option_value};
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) const ARCHITECTURE: &str = "muse-glimmer";
pub(crate) const DIRECTORY: &str = "glimmer-0.1.93";
/// The name Strata's own updater keeps this engine under.
pub(crate) const SHAPE: &str = "glimmer";
pub(crate) const TOKENIZER: &str = "--glimmer-tokenizer";
/// The program's name, without the suffix of the system.
pub(crate) const ENGINE: &str = "strata-glimmer";
const FAMILY: &str = "Strata Muse";
const MAX_CONTEXT: u32 = 1_048_576;
/// The options a row, a preset or a request may state.
const POLICY: [&str; 10] = [
    "--temperature",
    "--top-p",
    "--top-k",
    "--default-max-tokens",
    "--reasoning-effort",
    "--batch",
    "--slots",
    "--vision",
    "--image-max-tokens",
    "--vram-reserve-mib",
];
const ENTRYPOINT: &str = concat!(
    "__name__ = 'inference_strata_glimmer'\n",
    include_str!("strata_adapter.py"),
    "\n",
    include_str!("strata_glimmer_adapter.py")
);

/// The engine of the component directory `component`.
pub(crate) fn program(component: &Path) -> PathBuf {
    component.join(format!("{ENGINE}{}", std::env::consts::EXE_SUFFIX))
}

/// The component a start from the runtime folder `root` runs.
pub(crate) fn component(root: &Path) -> PathBuf {
    super::strata_component::installed(root, (DIRECTORY, SHAPE), program)
}

/// Whether the arguments of a row are of this engine.
pub(crate) fn row(args: &[String]) -> bool {
    crate::launch::argv::has_option(args, TOKENIZER)
}

/// Whether a built command starts this engine.
pub(crate) fn launched(args: &[String]) -> bool {
    last_option_value(args, &["--engine-exe"]).is_some_and(|engine| {
        Path::new(&engine)
            .file_stem()
            .is_some_and(|name| name == ENGINE)
    })
}

/// The DFlash draft model beside the weights, by the name every publisher gives it.
fn draft_beside(model: &Path) -> Option<PathBuf> {
    std::fs::read_dir(model.parent()?)
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("dflash-") && name.contains(ARCHITECTURE) && name.ends_with(".gguf")
        })
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .min()
}

pub(super) fn command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let launch = strata_launch(FAMILY, config, model, request)?;
    if model.context > MAX_CONTEXT {
        return Err(LaunchError::InvalidOptionValue {
            family: FAMILY,
            name: "--max-context".into(),
            value: model.context.to_string(),
        });
    }
    let file = config.settings.model_dir.join(&model.file);
    let tokenizer =
        last_option_value(&model.args, &[TOKENIZER]).ok_or(LaunchError::MissingPolicyValue {
            family: FAMILY,
            name: TOKENIZER,
        })?;
    let draft = draft_beside(&file);
    let mut args = vec!["-c".into(), ENTRYPOINT.into()];
    push_path_options(
        &mut args,
        [
            ("--runtime-dir", launch.root.to_owned()),
            ("--server-script", launch.root.join("serve/server.py")),
            ("--engine-exe", program(&component(launch.root))),
            ("--model", file),
            ("--tokenizer", PathBuf::from(tokenizer)),
        ],
    );
    push_path_options(&mut args, draft.map(|path| ("--draft", path)));
    push_server_identity(&mut args, &launch, model.context);
    let policy = policy(model, typed, resolve_preset(config, request)?, request)?;
    args.extend(super::strata_vision::reader_args(
        config, model, &policy, None,
    )?);
    args.extend(policy);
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
    let row = filter_options(&model.args, &[TOKENIZER]);
    for (origin, source) in typed_launch_sources((&typed.args, &row), preset, request) {
        let mut values = BTreeMap::new();
        let flags = parse_policy(
            BackendKind::Strata.spec(),
            origin,
            source,
            &mut values,
            model.context,
        )?;
        let mut names = flags.into_iter().chain(values.keys().copied());
        if let Some(name) = names.find(|name| !POLICY.contains(name)) {
            return Err(LaunchError::UnsupportedOption {
                family: FAMILY,
                origin,
                name: name.into(),
            });
        }
        args.extend_from_slice(source);
    }
    Ok(args)
}
