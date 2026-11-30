//! Names and digests that identify a model key or a launch.
//!
//! Pure functions of their input, with no module dependencies: the prompt cache, the model
//! history and the Strata adapter all key persistent files by them, so they sit below all three.

/// Marks a prompt-cache state file; the cache keeps its metadata and checkpoint files beside it.
pub(crate) const STATE_SUFFIX: &str = ".state";

/// Model keys carry dots and dashes; keep those and refuse anything that could
/// escape the cache directory.
pub(crate) fn sanitize_key(model_key: &str) -> String {
    model_key
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

pub(crate) fn state_file_name(model_key: &str) -> String {
    format!("{}{STATE_SUFFIX}", sanitize_key(model_key))
}

pub(crate) fn learned_profile_file_name(model_key: &str) -> String {
    let safe = std::path::PathBuf::from(state_file_name(model_key));
    // A name that ends in `.state` always has a stem; the fallback keeps this total.
    let stem = safe.file_stem().map_or_else(
        || sanitize_key(model_key),
        |stem| stem.to_string_lossy().into_owned(),
    );
    // Sanitizing alone merges keys such as parent/a and parent_a. The native
    // profile validates only geometry, so retain a digest of the complete key.
    let digest = fingerprint(&[format!("model-key:{model_key}")]);
    format!("{stem}-{digest}.experts")
}

/// The launch arguments without the staging transport, which only moves a saved state and
/// decides nothing about its geometry.
pub(crate) fn without_staging_transport(args: &[String]) -> Vec<String> {
    without_option(args, "--slot-save-stage-path")
}

/// The launch arguments without the directory saved prompt states are kept in. It decides neither
/// speed nor geometry, so the speed-history profile leaves it out; the prompt-cache identity
/// does not (`fingerprint` keeps it): the states live in that directory.
pub(crate) fn without_slot_save_path(args: &[String]) -> Vec<String> {
    without_option(args, "--slot-save-path")
}

/// `args` without the option `name` and its value, spelled `name value` or `name=value`.
fn without_option(args: &[String], name: &str) -> Vec<String> {
    let inline = format!("{name}=");
    let mut retained = Vec::new();
    let mut arguments = args.iter();
    while let Some(argument) = arguments.next() {
        if argument == name {
            arguments.next();
        } else if !argument.starts_with(&inline) {
            retained.push(argument.clone());
        }
    }
    retained
}

/// Stable digest of the arguments that decide the cache geometry.
pub(crate) fn fingerprint(args: &[String]) -> String {
    // Only cache transport is excluded; model, native sources, performance
    // options and environment remain part of their respective identities.
    digest(&performance_args(&without_staging_transport(args)))
}

/// FNV-1a keeps this dependency-free; it guards against an accidental mismatch, not against
/// a crafted collision.
pub(crate) fn digest(args: &[String]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for arg in args {
        for byte in arg.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Options whose value changes neither speed nor cache geometry, with the value.
const IGNORED_VALUES: &[&str] = &[
    "--host",
    "--port",
    "--alias",
    "-a",
    "--model-id",
    "--served-model-name",
    "--request-log-jsonl",
    "--log-stats-interval-ms",
    "--stats-interval",
    "--temp",
    "--temperature",
    "--top-k",
    "--top-p",
    "--min-p",
    "--repeat-penalty",
    "--repeat-last-n",
    "--presence-penalty",
    "--frequency-penalty",
    "--dry-multiplier",
    "--dry-base",
    "--dry-allowed-length",
    "--dry-penalty-last-n",
    "--mirostat",
    "--mirostat-lr",
    "--mirostat-ent",
    "--seed",
    "-s",
    "--reasoning",
    "--reasoning-effort",
    "--reasoning-budget",
    "--reasoning-budget-message",
    "--reasoning-format",
    "--chat-template-kwargs",
    "--chat-template",
    "--verbosity",
    "-n",
    "--predict",
    "--n-predict",
    "--default-max-tokens",
];
/// Flags that change neither.
const IGNORED_FLAGS: &[&str] = &[
    "--metrics",
    "--preserve-thinking",
    "--reasoning-preserve",
    "--no-reasoning-preserve",
    "--log-disable",
    "--jinja",
];

/// The launch arguments that decide speed and cache geometry: aliases folded to one spelling,
/// options that never change either dropped, and the known value options in a fixed order.
pub(crate) fn performance_args(args: &[String]) -> Vec<String> {
    let mut kept = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        let (name, inline_value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(name, value)| (name, Some(value)));
        let inline = inline_value.is_some();
        if IGNORED_FLAGS.contains(&name) {
            index += 1;
        } else if IGNORED_VALUES.contains(&name) {
            index += if inline { 1 } else { 2 };
        } else {
            let name = canonical_option(name);
            kept.push(name.to_string());
            if let Some(value) = inline_value {
                kept.push(value.to_string());
            }
            index += 1;
        }
    }
    canonical_performance_order(&kept)
}

/// The spelling this module keeps for an option that has several.
fn canonical_option(name: &str) -> &str {
    match name {
        "-c" | "--ctx_size" | "--max-context" | "--max-seq-len-override" => "--ctx-size",
        "-b" => "--batch-size",
        "-ub" => "--ubatch-size",
        "-t" => "--threads",
        "-tb" => "--threads-batch",
        "-ctk" => "--cache-type-k",
        "-ctv" => "--cache-type-v",
        "-np" => "--parallel",
        "-m" => "--model",
        "-mm" => "--mmproj",
        "-ngl" | "--n-gpu-layers" => "--gpu-layers",
        "-fa" => "--flash-attn",
        "--spec-type" => "--spec",
        _ => name,
    }
}

fn canonical_performance_order(args: &[String]) -> Vec<String> {
    const KNOWN_VALUES: &[&str] = &[
        "--model",
        "--mmproj",
        "--ctx-size",
        "--batch-size",
        "--ubatch-size",
        "--threads",
        "--threads-batch",
        "--cache-type-k",
        "--cache-type-v",
        "--parallel",
        "--gpu-layers",
        "--flash-attn",
        "--spec",
        "--draft-tokens",
        "--kv-capacity",
        "--max-concurrency",
        "--prefill-chunk",
        "--kv-dtype",
        "--num-tokens",
        "--max-prefill-length",
        "--moe-cache-size",
        "--quant-backend",
        "--ple-backend",
        "--moe-strategy",
        "--memory-ratio",
        "--max-running-requests",
    ];
    let mut ordered = Vec::new();
    let mut known = std::collections::BTreeMap::new();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if KNOWN_VALUES.contains(&arg.as_str())
            && let Some(value) = args.get(index + 1)
            && (!value.starts_with('-') || value.parse::<f64>().is_ok())
        {
            known.insert(arg.clone(), value.clone());
            index += 2;
        } else {
            for (name, value) in std::mem::take(&mut known) {
                ordered.extend([name, value]);
            }
            ordered.push(arg.clone());
            index += 1;
        }
    }
    for (name, value) in known {
        ordered.extend([name, value]);
    }
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_file_name_keeps_distinct_keys_distinct() {
        // Sanitizing puts both keys on one cache state file ...
        assert_eq!(state_file_name("parent/a"), state_file_name("parent_a"));
        // ... so a file that must not be shared carries a digest of the complete key.
        assert_ne!(
            learned_profile_file_name("parent/a"),
            learned_profile_file_name("parent_a")
        );
        assert_eq!(
            learned_profile_file_name("parent/a"),
            learned_profile_file_name("parent/a")
        );
    }

    /// The names are on-disk: a native profile saved under one is looked up under it by the next
    /// launch, so a change of the digest orphans every learned profile.
    #[test]
    fn learned_profile_file_names_keep_their_pinned_values() {
        assert_eq!(
            learned_profile_file_name("parent/a"),
            "parent_a-f54155749a9ffddf.experts"
        );
        assert_eq!(
            learned_profile_file_name("parent_a"),
            "parent_a-e41c557585672a0f.experts"
        );
    }

    #[test]
    fn fingerprint_ignores_port_sampling_and_presentation() {
        let first = [
            "-c", "4096", "--port", "8081", "--temp", "0.7", "--alias", "first",
        ]
        .map(str::to_owned);
        let second =
            ["-c", "4096", "--port=8082", "--temp=0.1", "--alias=second"].map(str::to_owned);
        assert_eq!(fingerprint(&first), fingerprint(&second));
    }

    #[test]
    fn fingerprint_tracks_argument_changes() {
        let base = vec!["-c".to_string(), "262144".to_string()];
        let changed = vec!["-c".to_string(), "131072".to_string()];
        assert_eq!(fingerprint(&base), fingerprint(&base.clone()));
        assert_ne!(fingerprint(&base), fingerprint(&changed));
    }

    #[test]
    fn fingerprint_separates_argument_boundaries() {
        let split = vec!["-ctk".to_string(), "f16".to_string()];
        let joined = vec!["-ctkf16".to_string()];
        assert_ne!(fingerprint(&split), fingerprint(&joined));
    }

    #[test]
    fn state_file_name_cannot_escape_the_cache_directory() {
        assert_eq!(
            state_file_name("../../etc/passwd"),
            ".._.._etc_passwd.state"
        );
        assert_eq!(
            state_file_name("example-3.8-iq4-xs-262k"),
            "example-3.8-iq4-xs-262k.state"
        );
    }
}

#[cfg(test)]
mod limits_tests;
