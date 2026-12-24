//! A Strata model this app has no launch of its own for: the installed Strata's own setup prepared
//! it (`product::service::strata_setup`) and wrote how it starts. The row names that result with
//! [`RESULT`], which is also what marks a row as one of these. The engine programs of the model
//! families lie in the runtime's [`COMPONENTS`] folder, where Strata's own updater keeps them.

use super::common::{
    CommandParts, assemble_command, parse_policy, push_path_options, push_server_identity,
    resolve_preset, strata_env, strata_launch, typed_launch_sources,
};
use crate::backend_kind::BackendKind;
use crate::config::{Config, ModelConfig};
use crate::launch::argv::{filter_options, has_option, last_option_value};
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The option of a row that names the setup's result.
pub(crate) const RESULT: &str = "--strata-setup";
/// The folder of the runtime Strata's own updater installs the engine programs in.
pub(crate) const COMPONENTS: &str = "components";
const FAMILY: &str = "Strata";
/// The options a row, a preset or a request may state: the rest is the setup's.
const POLICY: [&str; 6] = [
    "--temperature",
    "--top-p",
    "--top-k",
    "--default-max-tokens",
    "--reasoning-effort",
    "--vision",
];
const ENTRYPOINT: &str = concat!(
    "__name__ = 'inference_strata_setup'\n",
    include_str!("strata_adapter.py"),
    "\n",
    include_str!("strata_setup_adapter.py")
);

/// Whether the arguments of a row are of a model Strata's own setup prepared.
pub(crate) fn row(args: &[String]) -> bool {
    has_option(args, RESULT)
}

/// Whether a built command starts such a model with its pictures on.
pub(crate) fn reads_images(args: &[String]) -> bool {
    has_option(args, "--setup-result") && has_option(args, "--vision")
}

pub(super) fn command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let launch = strata_launch(FAMILY, config, model, request)?;
    let result = last_option_value(&model.args, &[RESULT]).map(PathBuf::from);
    let result = result.ok_or(LaunchError::MissingPolicyValue {
        family: FAMILY,
        name: RESULT,
    })?;
    let mut args = vec!["-c".into(), ENTRYPOINT.into()];
    push_path_options(
        &mut args,
        [
            ("--runtime-dir", launch.root.to_owned()),
            ("--server-script", launch.root.join("serve/server.py")),
            ("--setup-result", result),
            ("--model", config.settings.model_dir.join(&model.file)),
            ("--components", components(launch.root)),
        ],
    );
    push_server_identity(&mut args, &launch, model.context);
    args.extend(policy(
        model,
        typed,
        resolve_preset(config, request)?,
        request,
    )?);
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

/// The components folder of the runtime folder `root`.
pub(crate) fn components(root: &Path) -> PathBuf {
    root.join(COMPONENTS)
}

fn policy(
    model: &ModelConfig,
    typed: &TypedRow,
    preset: &[String],
    request: &LaunchRequest,
) -> Result<Vec<String>, LaunchError> {
    let mut args = Vec::new();
    let row = filter_options(&model.args, &[RESULT]);
    for (origin, source) in typed_launch_sources((&typed.args, &row), preset, request) {
        let mut values = BTreeMap::new();
        let spec = BackendKind::Strata.spec();
        let flags = parse_policy(spec, origin, source, &mut values, model.context)?;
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
