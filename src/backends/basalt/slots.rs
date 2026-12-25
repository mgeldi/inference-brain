//! Basalt slot options by release. Release 0.6 replaced divided contexts with a per-request ceiling.
//! Release 0.8 declares its parser options in `data/flags.toml` instead of literal `add_argument` calls.

use crate::args::last_stated_value_of;
use crate::backend_kind::basalt::{
    FULL_CONTEXT, KV_POOL, KV_POOL_VALUE_FULL, KV_POOL_VALUE_ON, LEGACY_SLOT_COUNT, NO_KV_POOL,
    SLOT_COUNT, SLOT_COUNT_FLAGS,
};
use crate::config::{ModelConfig, schema_v2::SlotPolicy};
use crate::file_memo::FileMemo;
use crate::launch::LaunchError;
use crate::launch::argv::{has_option, last_stated_value};
use crate::platform::exec::find_executable_on_path;
use crate::platform::fs::open_regular_within;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_CONFIG_BYTES: u64 = 256 * 1024;
const MAX_FLAG_TABLE_BYTES: u64 = 512 * 1024;

/// Basalt 0.6 introduced the pool. The count flag changed separately in 0.7, and the pool flag
/// took a value in 0.8.
#[derive(Clone, Copy, Default)]
pub(super) struct InstalledCli {
    pub(super) per_request: bool,
    max_running: bool,
    parallel: bool,
    kv_pool_value: bool,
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

fn read_text(path: &Path, limit: u64) -> Option<String> {
    let mut text = String::new();
    open_regular_within(path, limit)
        .and_then(|file| file.take(limit).read_to_string(&mut text))
        .ok()?;
    Some(text)
}

fn read_cli(root: &Path) -> Option<InstalledCli> {
    static READ: FileMemo<Option<InstalledCli>> = FileMemo::new();
    let files = [root.join("serve/config.py"), root.join("data/flags.toml")];
    READ.of(&files, || parse_cli(&files))
}

fn parse_cli([parser, flags]: &[PathBuf; 2]) -> Option<InstalledCli> {
    let parser = read_text(parser, MAX_CONFIG_BYTES)?;
    let table = read_text(flags, MAX_FLAG_TABLE_BYTES)
        .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
        .unwrap_or_default();
    let server = table.get("server").and_then(toml::Value::as_table);
    Some(InstalledCli {
        per_request: has_flag(&parser, server, "kv-pool"),
        max_running: has_flag(&parser, server, "max-running"),
        parallel: has_flag(&parser, server, "parallel"),
        kv_pool_value: pool_takes_value(server),
    })
}

/// A flag is offered either literally by the parser source or as a key of the flags table's server section.
fn has_flag(parser: &str, server: Option<&toml::Table>, flag: &str) -> bool {
    parser.contains(&format!("ap.add_argument(\"--{flag}\""))
        || server.is_some_and(|table| table.contains_key(flag))
}

/// Release 0.8 declares `--kv-pool` with a value (`on|full|N`); older releases use a boolean switch.
fn pool_takes_value(server: Option<&toml::Table>) -> bool {
    server
        .and_then(|table| table.get("kv-pool"))
        .and_then(toml::Value::as_table)
        .and_then(|entry| entry.get("flag"))
        .and_then(toml::Value::as_table)
        .is_some_and(|flag| {
            flag.get("value").is_some()
                && flag.get("action").and_then(toml::Value::as_str) != Some("on-off")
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum PoolMode {
    Shared,
    Fixed,
}

/// A pool spelling from the sources: its mode and a token floor to keep when one was stated.
struct PoolChoice {
    mode: PoolMode,
    value: Option<String>,
}

/// How one word of the options list is read by the pool parser.
enum PoolStep {
    Choice { choice: PoolChoice, consumes: bool },
    Keep,
}

/// Read one word and its following value, when the word is a pool spelling.
fn pool_step(word: &str, next: Option<&str>) -> PoolStep {
    if word == KV_POOL {
        let (choice, consumes) = pool_mode_after(next);
        return PoolStep::Choice { choice, consumes };
    }
    if word == FULL_CONTEXT || word == NO_KV_POOL {
        return PoolStep::Choice {
            choice: PoolChoice {
                mode: PoolMode::Fixed,
                value: None,
            },
            consumes: false,
        };
    }
    match inline_pool_choice(word) {
        Some(choice) => PoolStep::Choice {
            choice,
            consumes: false,
        },
        None => PoolStep::Keep,
    }
}

/// Remove every pool spelling from `options` and return the last mode it named. Rows may still
/// carry the boolean pair or `--slot-full-context`; 0.8 takes values and no longer accepts them.
fn take_pool_switch(options: &mut Vec<String>) -> Option<PoolChoice> {
    let mut chosen = None;
    let mut kept = Vec::with_capacity(options.len());
    let words = std::mem::take(options);
    let mut index = 0;
    while index < words.len() {
        let step = pool_step(&words[index], words.get(index + 1).map(String::as_str));
        match step {
            PoolStep::Choice { choice, consumes } => {
                chosen = Some(choice);
                index += 1 + usize::from(consumes);
            }
            PoolStep::Keep => {
                kept.push(words[index].clone());
                index += 1;
            }
        }
    }
    *options = kept;
    chosen
}

fn pool_mode_after(value: Option<&str>) -> (PoolChoice, bool) {
    let Some(text) = value else {
        return (
            PoolChoice {
                mode: PoolMode::Shared,
                value: None,
            },
            false,
        );
    };
    if text == KV_POOL_VALUE_FULL {
        return (
            PoolChoice {
                mode: PoolMode::Fixed,
                value: None,
            },
            true,
        );
    }
    if text == KV_POOL_VALUE_ON {
        return (
            PoolChoice {
                mode: PoolMode::Shared,
                value: None,
            },
            true,
        );
    }
    if is_pool_tokens(text) {
        return (
            PoolChoice {
                mode: PoolMode::Shared,
                value: Some(text.to_owned()),
            },
            true,
        );
    }
    (
        PoolChoice {
            mode: PoolMode::Shared,
            value: None,
        },
        false,
    )
}

fn inline_pool_choice(word: &str) -> Option<PoolChoice> {
    let value = word.strip_prefix(KV_POOL)?.strip_prefix('=')?;
    let mode = if value == KV_POOL_VALUE_FULL {
        PoolMode::Fixed
    } else {
        PoolMode::Shared
    };
    let stored = (mode == PoolMode::Shared && value != KV_POOL_VALUE_ON).then(|| value.to_owned());
    Some(PoolChoice {
        mode,
        value: stored,
    })
}

/// A token count the pool flag accepts: digits with an optional `k` or `M`.
fn is_pool_tokens(text: &str) -> bool {
    let digits = text
        .strip_suffix('k')
        .or_else(|| text.strip_suffix('M'))
        .unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Render the current server's switch explicitly so the planner can read the budget in its units.
/// A legacy full-context switch keeps the old independent per-slot allocations.
pub(super) fn adapt(
    options: &mut Vec<String>,
    model: &ModelConfig,
    cli: &InstalledCli,
) -> Result<u32, LaunchError> {
    gpu_layout(options)?;
    let profile = model.profile.as_ref();
    let policy = profile.and_then(|value| value.slot_policy);
    let stated = take_pool_switch(options);
    let default_mode = if matches!(
        policy,
        Some(SlotPolicy::Replicated | SlotPolicy::SplitEvenly)
    ) {
        PoolMode::Fixed
    } else {
        PoolMode::Shared
    };
    let mut mode = stated.as_ref().map_or(default_mode, |choice| choice.mode);
    let per_slot = profile.and_then(|value| value.context_per_slot);
    let count =
        last_stated_value_of(options, SLOT_COUNT_FLAGS).and_then(|value| value.parse::<u32>().ok());
    let context = if let Some(context) = per_slot {
        context
    } else if policy == Some(SlotPolicy::SplitEvenly) && stated.is_none() {
        (model.context / count.unwrap_or(1).max(1)).max(256)
    } else {
        model.context
    };
    // A single slot takes the shared default: older releases reject `--no-kv-pool` there.
    if count == Some(1) {
        mode = PoolMode::Shared;
    }
    let floor = match (
        mode,
        stated.as_ref().and_then(|choice| choice.value.as_deref()),
    ) {
        (PoolMode::Shared, Some(value)) => Some(value),
        _ => None,
    };
    push_pool_switch(options, mode, floor, cli);
    Ok(context)
}

fn push_pool_switch(
    options: &mut Vec<String>,
    mode: PoolMode,
    floor: Option<&str>,
    cli: &InstalledCli,
) {
    if !cli.kv_pool_value {
        let word = if mode == PoolMode::Fixed {
            NO_KV_POOL
        } else {
            KV_POOL
        };
        options.push(word.to_owned());
        return;
    }
    options.push(KV_POOL.to_owned());
    let rendered = match (mode, floor) {
        (PoolMode::Fixed, _) => KV_POOL_VALUE_FULL,
        (PoolMode::Shared, Some(value)) => value,
        (PoolMode::Shared, None) => KV_POOL_VALUE_ON,
    };
    options.push(rendered.to_owned());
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
