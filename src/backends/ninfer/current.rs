//! NInfer's byte-based CLI, identified by the option schema of the installed build.

use crate::file_memo::FileMemo;
use crate::launch::LaunchError;
use crate::platform::fs::open_regular_within;
use std::io::Read;
use std::path::Path;

/// The managed recipe ships the upstream option table. A source build may use either
/// build/apps or the upstream build/rtx5090-release/apps preset.
pub(super) fn byte_capacity(program: &Path) -> bool {
    let Some(bin) = program.parent() else {
        return false;
    };
    if !bin.join("../lib/libninfer_ops.so").is_file() {
        return false;
    }
    static READ: FileMemo<bool> = FileMemo::new();
    let schemas = [
        "ninfer-cli-schema.cpp",
        "../../src/product/config/schema.cpp",
        "../../../src/product/config/schema.cpp",
    ]
    .map(|relative| bin.join(relative));
    READ.of(&schemas, || {
        schemas.iter().any(|schema| {
            let mut text = String::new();
            open_regular_within(schema, 128 * 1024)
                .and_then(|file| file.take(128 * 1024).read_to_string(&mut text))
                .is_ok()
                && text.contains("\"--context-capacity\"")
        })
    })
}

/// The upstream byte-pool CLI can place a model's PLE table on the host or read it from disk.
pub(crate) fn may_place_ple_off_card(args: &[String]) -> bool {
    crate::launch::argv::has_option(args, "--context-capacity")
        && matches!(
            crate::args::last_stated_value(args, "--ple-placement"),
            None | Some("auto" | "host" | "disk")
        )
}

/// Translate the options whose units or names changed. A token budget cannot be converted to
/// bytes without the engine's model- and deployment-specific memory plan.
pub(super) fn adapt(
    args: &mut Vec<String>,
    explicit_tokens: Option<&str>,
) -> Result<(), LaunchError> {
    if let Some(tokens) = explicit_tokens.filter(|value| *value != "auto") {
        return Err(LaunchError::NInferBytePool {
            tokens: tokens.to_owned(),
        });
    }
    let mut converted = Vec::with_capacity(args.len());
    let native_pool = crate::launch::argv::has_option(args, "--context-capacity");
    let mut source = std::mem::take(args).into_iter();
    while let Some(arg) = source.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(f, v)| (f, Some(v)));
        match flag {
            "--kv-capacity" => {
                if inline.is_none() {
                    source.next();
                }
                if !native_pool {
                    converted.extend(["--context-capacity".to_owned(), "auto".to_owned()]);
                }
            }
            "--lm-head-draft" => {
                converted.extend(["--proposal-head".to_owned(), "optimized".to_owned()])
            }
            "--ngram-draft-tokens"
            | "--ngram-archive-mib"
            | "--ngram-session-mib"
            | "--vision-residency"
            | "--vision-offload"
            | "--vision-cpu"
            | "--cuda-memory-policy" => {
                return Err(LaunchError::NInferForkOption {
                    option: flag.to_owned(),
                });
            }
            "--kv-headroom-mib" | "--vram-headroom-mib" => {
                return Err(LaunchError::NInferHeadroom {
                    option: flag.to_owned(),
                });
            }
            "--kv-dtype"
            | "--default-max-tokens"
            | "--default-thinking-budget"
            | "--log-stats-interval-ms" => {
                let value = inline
                    .map(str::to_owned)
                    .or_else(|| source.next())
                    .ok_or_else(|| LaunchError::NInferOptionNeedsValue {
                        option: flag.to_owned(),
                    })?;
                converted.extend(translated_value(flag, value)?);
            }
            _ => converted.push(arg),
        }
    }
    *args = converted;
    Ok(())
}

fn translated_value(flag: &str, value: String) -> Result<[String; 2], LaunchError> {
    let (name, value) = match flag {
        "--default-max-tokens" => ("--max-tokens", value),
        "--default-thinking-budget" => ("--thinking-budget", value),
        "--log-stats-interval-ms" => ("--stats-interval", format!("{value}ms")),
        "--kv-dtype" if value.starts_with("rk") => {
            return Err(LaunchError::InvalidOptionValue {
                family: "upstream NInfer",
                name: flag.to_owned(),
                value,
            });
        }
        _ => (flag, value),
    };
    Ok([name.to_owned(), value])
}

#[cfg(test)]
mod tests {
    use super::may_place_ple_off_card;

    #[test]
    fn the_current_default_and_explicit_host_capable_ple_policies_allow_offload() {
        for (command, expected) in [
            ("--context-capacity auto --ple-placement auto", true),
            ("--context-capacity=8GiB --ple-placement host", true),
            ("--context-capacity auto --ple-placement=disk", true),
            (
                "--context-capacity auto --ple-placement auto --ple-placement=device",
                false,
            ),
            ("--context-capacity auto", true),
            ("--kv-capacity auto --ple-placement host", false),
        ] {
            let args = command
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            assert_eq!(may_place_ple_off_card(&args), expected, "{command}");
        }
    }
}
