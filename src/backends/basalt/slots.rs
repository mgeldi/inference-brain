//! Basalt's two server CLIs. Release 0.6 replaced divided contexts with a per-request ceiling.

use crate::backend_kind::basalt::{FULL_CONTEXT, KV_POOL, NO_KV_POOL};
use crate::config::{ModelConfig, schema_v2::SlotPolicy};
use crate::launch::LaunchError;
use crate::launch::argv::{has_option, last_stated_value};
use crate::platform::exec::find_executable_on_path;
use crate::platform::fs::open_regular_within;
use std::io::Read;
use std::path::Path;

const MAX_CONFIG_BYTES: u64 = 256 * 1024;

/// Inspect the installed parser, including adopted and renamed release directories.
pub(super) fn per_request(program: &Path) -> bool {
    let found = if program.components().count() == 1 {
        find_executable_on_path(program.as_os_str(), std::env::var_os("PATH").as_deref())
    } else {
        Some(program.to_path_buf())
    };
    let Some(program) = found.map(|p| p.canonicalize().unwrap_or(p)) else {
        return false;
    };
    let Some(root) = program.parent().and_then(Path::parent) else {
        return false;
    };
    recognizes_pool(root) || (root.ends_with("build") && root.parent().is_some_and(recognizes_pool))
}

fn recognizes_pool(root: &Path) -> bool {
    let mut text = String::new();
    open_regular_within(&root.join("serve/config.py"), MAX_CONFIG_BYTES)
        .and_then(|file| file.take(MAX_CONFIG_BYTES).read_to_string(&mut text))
        .is_ok()
        && text.contains("ap.add_argument(\"--kv-pool\"")
}

/// Render the current server's switch explicitly so the planner can read the budget in its units.
/// A legacy full-context switch keeps the old independent per-slot allocations.
pub(super) fn adapt(options: &mut Vec<String>, model: &ModelConfig) -> Result<u32, LaunchError> {
    gpu_layout(options)?;
    let profile = model.profile.as_ref();
    let policy = profile.and_then(|value| value.slot_policy);
    let mut pooling = !matches!(
        policy,
        Some(SlotPolicy::Replicated | SlotPolicy::SplitEvenly)
    );
    let has_switch = options
        .iter()
        .any(|arg| matches!(arg.as_str(), KV_POOL | FULL_CONTEXT | NO_KV_POOL));
    options.retain(|arg| match arg.as_str() {
        KV_POOL => {
            pooling = true;
            false
        }
        FULL_CONTEXT | NO_KV_POOL => {
            pooling = false;
            false
        }
        _ => true,
    });
    let per_slot = profile.and_then(|value| value.context_per_slot);
    let context = if let Some(context) = per_slot {
        context
    } else if policy == Some(SlotPolicy::SplitEvenly) && !has_switch {
        let count = crate::args::last_stated_value(options, "--parallel")
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(1)
            .max(1);
        (model.context / count).max(256)
    } else {
        model.context
    };
    options.push(if pooling { KV_POOL } else { NO_KV_POOL }.into());
    Ok(context)
}

/// The old automatic placement had several model-specific meanings. The owner must choose
/// the replacement for a multi-GPU row; the engine still accepts an ordinary single device.
fn gpu_layout(args: &[String]) -> Result<(), LaunchError> {
    for option in ["--diag-split-at", "--no-peer-prefill"] {
        if has_option(args, option) {
            return Err(LaunchError::BasaltRetiredGpuOption { option });
        }
    }
    if let Some(cards) = last_stated_value(args, "--gpu")
        && (cards == "auto" || (cards.contains(',') && !has_option(args, "--gpu-mode")))
    {
        return Err(LaunchError::BasaltGpuLayout {
            cards: cards.to_owned(),
        });
    }
    Ok(())
}
