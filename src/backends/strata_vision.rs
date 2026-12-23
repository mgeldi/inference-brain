//! What an images launch of a Strata shape engine (Qwen4, Muse) hands its adapter: the projector
//! the row's `mmproj` names and, for an engine whose reader is a program of its own, that program.
//! The row's own words (`--vision`, `--image-max-tokens`, `--vram-reserve-mib`) are the ones the
//! images switch writes for every Strata row (`product::vision`).

use crate::config::{Config, ModelConfig};
use crate::launch::LaunchError;
use crate::launch::argv::{has_option, last_option_value};
use std::path::Path;

/// The adapter's reader arguments for the row's `policy`; none when it states no images.
pub(super) fn reader_args(
    config: &Config,
    model: &ModelConfig,
    policy: &[String],
    program: Option<&Path>,
) -> Result<Vec<String>, LaunchError> {
    if !has_option(policy, "--vision") {
        return Ok(Vec::new());
    }
    let projector = model
        .mmproj_path(&config.settings.model_dir)
        .ok_or_else(|| LaunchError::VisionWithoutProjector {
            engine: "Strata",
            model: model.key.clone(),
        })?;
    if last_option_value(policy, &["--image-max-tokens"]).is_none() {
        return Err(LaunchError::MissingPolicyValue {
            family: "Strata",
            name: "--image-max-tokens",
        });
    }
    let mut args = vec!["--mmproj".to_owned(), projector.display().to_string()];
    if let Some(program) = program {
        args.extend(["--vision-exe".to_owned(), program.display().to_string()]);
    }
    Ok(args)
}
