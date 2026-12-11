//! Basalt slot options by release. Release 0.6 replaced divided contexts with a per-request ceiling.

use crate::args::last_stated_value_of;
use crate::backend_kind::basalt::{
    FULL_CONTEXT, KV_POOL, LEGACY_SLOT_COUNT, NO_KV_POOL, SLOT_COUNT, SLOT_COUNT_FLAGS,
};
use crate::config::{ModelConfig, schema_v2::SlotPolicy};
use crate::launch::LaunchError;
use crate::launch::argv::{has_option, last_stated_value};
use crate::platform::exec::find_executable_on_path;
use crate::platform::fs::open_regular_within;
use std::io::Read;
use std::path::Path;

const MAX_CONFIG_BYTES: u64 = 256 * 1024;

/// Basalt 0.6 introduced the pool. The count flag changed separately in 0.7.
#[derive(Default)]
pub(super) struct InstalledCli {
    pub(super) per_request: bool,
    max_running: bool,
    parallel: bool,
}

/// Inspect the installed parser, including adopted and renamed release directories.
pub(super) fn installed_cli(program: &Path) -> InstalledCli {
    let found = if program.components().count() == 1 {
        find_executable_on_path(program.as_os_str(), std::env::var_os("PATH").as_deref())
    } else {
        Some(program.to_path_buf())
    };
    let Some(program) = found.map(|p| p.canonicalize().unwrap_or(p)) else {
        return InstalledCli::default();
    };
    let Some(root) = program.parent().and_then(Path::parent) else {
        return InstalledCli::default();
    };
    read_cli(root)
        .or_else(|| read_cli(root.parent().filter(|_| root.ends_with("build"))?))
        .unwrap_or_default()
}

fn read_cli(root: &Path) -> Option<InstalledCli> {
    let mut text = String::new();
    open_regular_within(&root.join("serve/config.py"), MAX_CONFIG_BYTES)
        .and_then(|file| file.take(MAX_CONFIG_BYTES).read_to_string(&mut text))
        .ok()?;
    Some(InstalledCli {
        per_request: text.contains("ap.add_argument(\"--kv-pool\""),
        max_running: text.contains("ap.add_argument(\"--max-running\""),
        parallel: text.contains("ap.add_argument(\"--parallel\""),
    })
}

/// Use the installed server's slot flag while retaining the precedence of the argument sources.
pub(super) fn adapt_count(options: &mut [String], cli: &InstalledCli) {
    // Development builds that offer both switches use them for different model families.
    if cli.max_running && cli.parallel {
        return;
    }
    let (from, to) = if cli.max_running {
        (LEGACY_SLOT_COUNT, SLOT_COUNT)
    } else {
        (SLOT_COUNT, LEGACY_SLOT_COUNT)
    };
    for arg in options {
        if arg == from {
            *arg = to.to_owned();
        } else if let Some(value) = arg
            .strip_prefix(from)
            .and_then(|rest| rest.strip_prefix('='))
        {
            *arg = format!("{to}={value}");
        }
    }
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
    let count =
        last_stated_value_of(options, SLOT_COUNT_FLAGS).and_then(|value| value.parse::<u32>().ok());
    let context = if let Some(context) = per_slot {
        context
    } else if policy == Some(SlotPolicy::SplitEvenly) && !has_switch {
        (model.context / count.unwrap_or(1).max(1)).max(256)
    } else {
        model.context
    };
    // Basalt rejects --no-kv-pool with a single slot.
    options.push(
        if pooling || count == Some(1) {
            KV_POOL
        } else {
            NO_KV_POOL
        }
        .into(),
    );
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
