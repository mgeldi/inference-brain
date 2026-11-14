//! What the effective launch of a model says about its weights and performance: the fingerprint
//! that keys the speed history, and the size and placement facts the status views show.
//!
//! `from_launch` turns a `LaunchCommand` and its artifact into a `ProfileDescriptor`: an id (a
//! 128-bit FNV-1a hash of the backend, runtime, artifact, projector, auxiliary weights, the launch
//! arguments that affect performance, and the environment) and a short display label such as
//! `llama-cpp · ctx 262144 · K q8_0`. The hash is a compatibility fingerprint, not a security
//! digest. It reads file metadata only (path, size, mtime), never weights, names a missing file by
//! its path, and covers every shard of a split GGUF. A file the backend rewrites while it runs
//! (`runtime_written_options`) is left out, since its mtime changes on every stop, and so is the
//! directory saved prompt states go in (`--slot-save-path`): it changes neither speed nor cache
//! geometry, and a move of it must not start a new history. `model_history` keys its profiles by
//! this id.
//!
//! `weight_placement` says where a launch puts its weights: on the card, left to llama.cpp's own
//! fit (`AutoFit`, the default of a row with no `-ngl`), or partly in system memory because the
//! arguments say so; `offloads_weights` is the last of the three, the case in which the file size
//! is no estimate of the VRAM it takes. `artifact_bytes` is the size on disk of a model file,
//! its shards or a directory artifact.

use crate::backend_kind::BackendKind;
use crate::backend_kind::artifacts::artifact_files;
use crate::identity::{performance_args, without_slot_save_path};
use crate::launch::LaunchCommand;
use crate::launch::argv::{last_option_value, matches_option};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A launch profile as the model history keys it: a stable id and a short label for display.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProfileDescriptor {
    pub id: String,
    pub label: String,
}

/// Fingerprint the effective launch without reading weights or persisting
/// command/environment values. Known independent options use their effective
/// last value; unknown/positional arguments retain their order and boundaries.
pub(crate) fn from_launch(
    launch: &LaunchCommand,
    artifact: &Path,
    projector: Option<&Path>,
) -> ProfileDescriptor {
    // Where saved prompt states go is not a speed: the history of a row survives a move of the
    // cache directory. The prompt-cache identity keeps the path (`identity::fingerprint`).
    let args = performance_args(&without_slot_save_path(&launch.args));
    let environment = launch
        .env
        .iter()
        .cloned()
        .collect::<std::collections::BTreeMap<_, _>>();
    let identity = serde_json::json!({
        "version": 1,
        "architecture": std::env::consts::ARCH,
        "model": launch.model_key,
        "backend": launch.backend.as_str(),
        "runtime": file_identity(&launch.program),
        "artifact": artifact_identity(artifact),
        "projector": projector.map(artifact_identity),
        "launch_weights": launch_weight_identities(launch.backend, &launch.args),
        "args": args,
        "env": environment,
    });
    // FNV-1a 128 is a stable compatibility fingerprint, not a security digest.
    let mut hash = 0x6c62272e07bb014262b821756295c58d_u128;
    for byte in identity.to_string().into_bytes() {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(0x0000000001000000000000000000013b_u128);
    }
    let params = crate::launch::params::launch_params_json(&args);
    let mut labels = vec![launch.backend.as_str().to_string()];
    for (key, label) in [
        ("context", "ctx"),
        ("cache_type_k", "K"),
        ("cache_type_v", "V"),
        ("kv_dtype", "KV"),
        ("spec", "spec"),
        ("draft_tokens", "draft"),
    ] {
        // A value with a space in it is no setting but the text of an option an engine does not
        // have: the `-c` of a Python launcher (vLLM, Strata) states a script, not a context.
        if let Some(value) = (params.get(key).and_then(serde_json::Value::as_str))
            .filter(|value| !value.is_empty() && !value.contains(char::is_whitespace))
        {
            labels.push(format!("{label} {value}"));
        }
    }
    ProfileDescriptor {
        id: format!("{hash:032x}"),
        label: safe_label(&labels.join(" · ")),
    }
}

fn safe_label(raw: &str) -> String {
    let mut label = String::new();
    for character in raw.chars() {
        let character = if character.is_control() {
            ' '
        } else {
            character
        };
        if label.len() + character.len_utf8() > 253 {
            label.push('…');
            break;
        }
        label.push(character);
    }
    label
}

/// Path, size and mtime name the content well enough without tying the
/// identity to where it happens to live: a chmod bumps ctime and a FUSE, NFS
/// or overlayfs remount hands out new inodes, and neither changes a weight.
pub(crate) fn file_identity(path: &Path) -> serde_json::Value {
    // best effort: a missing artifact is identified by its path alone
    let metadata = path.metadata().ok();
    serde_json::json!({
        "path": path.to_string_lossy(),
        "bytes": metadata.as_ref().map(std::fs::Metadata::len),
        "modified_ns": metadata.and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos().to_string()),
    })
}

/// llama.cpp loads every numbered GGUF shard when given one shard's path.
/// Capture all of them, including missing files, without reading model bytes.
pub(crate) fn artifact_identity(path: &Path) -> serde_json::Value {
    let files = artifact_files(path);
    if files.len() == 1 {
        return file_identity(path);
    }
    let shards: Vec<_> = files.iter().map(|path| file_identity(path)).collect();
    serde_json::json!({ "selected": path.to_string_lossy(), "shards": shards })
}

/// Auxiliary weights change hidden states just as the primary model does.
/// Capture every repeated adapter/vector, while argument normalization also
/// handles aliases and inline paths. Reuse this for history and prompt caches.
///
/// A file the backend rewrites while it runs (`runtime_written_options`) is its state, not a
/// weight, and is left out: its size and mtime change on every stop.
pub(crate) fn launch_weight_identities(
    backend: BackendKind,
    args: &[String],
) -> Vec<serde_json::Value> {
    let rewritten = backend.capabilities().runtime_written_options;
    performance_args(args)
        .windows(2)
        .filter(|pair| !rewritten.contains(&pair[0].as_str()))
        .filter(|pair| {
            matches!(
                pair[0].as_str(),
                "--model"
                    | "--mmproj"
                    | "--model-draft"
                    | "-md"
                    | "--model-vocoder"
                    | "--lora"
                    | "--lora-scaled"
                    | "--control-vector"
                    | "--control-vector-scaled"
                    | "--server-script"
                    | "--engine-exe"
                    | "--vision-exe"
                    | "--expert-profile"
                    | "--pack"
                    | "--mtp"
                    | "--tokenizer"
                    | "--ple-file"
                    | "--embd-file"
                    | "--ple-shard"
            )
        })
        .map(|pair| {
            let path = Path::new(&pair[1]);
            match pair[0].as_str() {
                "--pack" => pack_identity(path),
                "--mtp" => directory_members_identity(path, crate::backends::strata::MTP_FILES),
                "--tokenizer" => {
                    directory_members_identity(path, crate::backends::strata::TOKENIZER_FILES)
                }
                _ => artifact_identity(path),
            }
        })
        .collect()
}

/// A ready-made pack (NVFP4) carries its experts in `experts.bin`; a pack whose
/// experts live in the model's GGUF has none. Naming the file only when it exists
/// leaves the pack's own member of the identity unchanged for every existing pack.
/// That alone does not keep a saved prompt state: the rest of the fingerprint
/// (the launch environment among it) still decides whether it is reused.
fn pack_identity(path: &Path) -> serde_json::Value {
    use crate::backend_kind::artifacts::STRATA_PACKED_EXPERTS as EXPERTS;
    let mut members = crate::backends::strata::PACK_FILES.to_vec();
    if path.join(EXPERTS).is_file() {
        members.push(EXPERTS);
    }
    directory_members_identity(path, &members)
}

fn directory_members_identity(path: &Path, members: &[&str]) -> serde_json::Value {
    let files: Vec<_> = members
        .iter()
        .map(|member| file_identity(&path.join(member)))
        .collect();
    serde_json::json!({ "directory": path.to_string_lossy(), "files": files })
}

/// Where the weights of a launch stand, as its arguments state it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WeightPlacement {
    /// Every weight on the card (or an engine that always puts them there): `-ngl` for all
    /// layers, or the engine's fit turned off with no layer count.
    Card,
    /// llama.cpp with no layer count and its fit on, which is what a row with `args = []` is. The
    /// builds these defaults were read from (b11574 and b11960, `llama-server --help`) default to
    /// `-ngl auto` and `--fit on`: the engine measures the free device memory when it loads, puts
    /// **every** layer on the card when the weights, the cache (for the `-c` the row states) and its compute
    /// buffers fit it less its fit target (`--fit-target`, 1024 MiB), and lowers the layer count
    /// until they do. A
    /// 4B model at `-c 32768` on a 32 GB card gets `-ngl -1` (all layers) from the same `--fit`
    /// code in `llama-fit-params`; with the target set to leave 29500 MiB free it gets `-ngl 7`.
    /// So the launch stands on the card when its estimate does (the engine's fit target of
    /// 1024 MiB is covered by the 2048 MiB allowance the estimate carries, not modelled apart), and
    /// is partly in system memory, the cache of the moved layers with them, when it does not:
    /// the fit rule and the estimate model exactly that.
    AutoFit,
    /// Part of the weights stays in system memory because the arguments say so: `--cpu-moe`,
    /// `--n-cpu-moe`, `-ot`, or a layer count below the catalog's 99 for "all".
    Offloaded,
}

/// Where the weights of a launch stand: `Offloaded` for any of llama.cpp's `--cpu-moe` /
/// `--n-cpu-moe`, `-ot` / `--override-tensor` or fewer layers than the model has (`-ngl` below the
/// catalog's 99 for "all"); `AutoFit` for no layer count (or `auto`) while the engine's fit is not
/// turned `off`; `Card` otherwise. The other engines load every weight into VRAM unless they are
/// told to offload with one of the explicit options.
///
/// A server applies the last of a repeated `-ngl` or `-fit`, so does this: the arguments of a
/// launch are the row's followed by the preset's, and the preset's layer count wins.
pub(crate) fn weight_placement(backend: BackendKind, args: &[String]) -> WeightPlacement {
    const EXPLICIT: &[&str] = &[
        "--cpu-moe",
        "-cmoe",
        "--n-cpu-moe",
        "-ncmoe",
        "-ot",
        "--override-tensor",
    ];
    if args
        .iter()
        .any(|arg| EXPLICIT.iter().any(|option| matches_option(arg, option)))
    {
        return WeightPlacement::Offloaded;
    }
    if !backend.capabilities().gpu_layer_offload {
        return WeightPlacement::Card;
    }
    let fit_on = || {
        last_option_value(args, &["-fit", "--fit"])
            .as_deref()
            .is_none_or(|fit| fit != "off")
    };
    let auto = |fit_on: bool| {
        if fit_on {
            WeightPlacement::AutoFit
        } else {
            WeightPlacement::Card
        }
    };
    match last_option_value(args, &["-ngl", "--gpu-layers", "--n-gpu-layers"]).as_deref() {
        Some("all") => WeightPlacement::Card,
        // `auto` is the engine's own default, spelled out.
        Some("auto") | None => auto(fit_on()),
        // 99 is how the catalog writes "every layer"; below zero is the old spelling of it.
        Some(layers) => match layers.parse::<i64>() {
            Ok(layers) if !(0..99).contains(&layers) => WeightPlacement::Card,
            _ => WeightPlacement::Offloaded,
        },
    }
}

/// Whether this launch keeps part of the weights off the card **by what its arguments state**, so
/// that the size of the file is no estimate of the VRAM it takes. A launch that leaves the layer
/// count to the engine's fit ([`WeightPlacement::AutoFit`]) is not one: the engine fills the card
/// first, and the estimate and the fit rule read it so.
pub(crate) fn offloads_weights(backend: BackendKind, args: &[String]) -> bool {
    weight_placement(backend, args) == WeightPlacement::Offloaded
}

/// How many bytes the weights take on disk: every shard of a split GGUF, or the regular files
/// of a directory artifact (two levels down at most, so a stray tree cannot make this slow).
/// `None` when a part is missing or unreadable: a size that is only partly known is no size.
pub(crate) fn artifact_bytes(path: &Path) -> Option<u64> {
    fn directory(path: &Path, depth: u32) -> Option<u64> {
        let mut total = 0_u64;
        for entry in std::fs::read_dir(path).ok()? {
            let entry = entry.ok()?;
            // Through links: a Hugging Face snapshot is a directory of symlinks to blobs, and
            // a link that goes nowhere is a missing part.
            let metadata = std::fs::metadata(entry.path()).ok()?;
            if metadata.is_dir() && depth < 2 {
                total = total.saturating_add(directory(&entry.path(), depth + 1)?);
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
        Some(total)
    }
    if path.is_dir() {
        return directory(path, 0);
    }
    artifact_files(path).iter().try_fold(0_u64, |total, file| {
        Some(total.saturating_add(std::fs::metadata(file).ok()?.len()))
    })
}

#[cfg(test)]
mod placement_tests;
#[cfg(test)]
mod slot_path_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::units::Port;

    fn command(args: &[&str]) -> LaunchCommand {
        LaunchCommand {
            program: "/nonexistent/inference-profile-test-runtime".into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            env: vec![],
            model_key: "model".to_string(),
            port: Port::from(8000),
            backend: BackendKind::LlamaCpp,
            backend_label: "llama.cpp".to_string(),
        }
    }

    #[test]
    fn profile_keeps_sampling_ports_and_telemetry_out_of_speed_identity() {
        let first = command(&["-c", "8192", "--temp", "0.7", "--port", "8000"]);
        let second = command(&[
            "-c",
            "8192",
            "--temp=0.2",
            "--port=9000",
            "--metrics",
            "--request-log-jsonl",
            "/tmp/request-log",
            "--log-stats-interval-ms",
            "500",
            "--reasoning",
            "on",
        ]);
        let artifact = Path::new("/nonexistent/model.gguf");
        assert_eq!(
            from_launch(&first, artifact, None).id,
            from_launch(&second, artifact, None).id
        );
        assert_eq!(
            from_launch(&first, artifact, None).label,
            from_launch(&second, artifact, None).label
        );
    }

    #[test]
    fn profile_normalizes_equivalent_option_aliases_and_inline_values() {
        let artifact = Path::new("/nonexistent/model.gguf");
        let short = command(&["-c", "8192", "-ctv", "q8_0", "-t", "8", "-b", "512"]);
        let long = command(&[
            "--ctx-size=8192",
            "--cache-type-v=q8_0",
            "--threads=8",
            "--batch-size=512",
        ]);
        assert_eq!(
            from_launch(&short, artifact, None),
            from_launch(&long, artifact, None)
        );
    }

    #[test]
    fn profile_keeps_both_backends_thinking_history_policy_out_of_identity() {
        let artifact = Path::new("/nonexistent/model.gguf");
        let original = from_launch(&command(&["-c", "8192"]), artifact, None);
        for flag in [
            "--reasoning-preserve",
            "--no-reasoning-preserve",
            "--preserve-thinking",
        ] {
            assert_eq!(
                original,
                from_launch(&command(&["-c", "8192", flag]), artifact, None)
            );
        }
    }

    #[test]
    fn profile_orders_known_options_but_retains_unknown_argument_boundaries() {
        let artifact = Path::new("/nonexistent/model.gguf");
        let one = command(&["-c", "8192", "-t", "8"]);
        let two = command(&["--threads", "8", "--ctx-size", "8192"]);
        assert_eq!(
            from_launch(&one, artifact, None),
            from_launch(&two, artifact, None)
        );
        let unknown = command(&["-c", "8192", "--future-option", "value", "-t", "8"]);
        let reordered_unknown = command(&["-t", "8", "--future-option", "value", "-c", "8192"]);
        assert_ne!(
            from_launch(&unknown, artifact, None).id,
            from_launch(&reordered_unknown, artifact, None).id
        );
    }

    #[test]
    fn profile_labels_llama_speculative_mode() {
        let artifact = Path::new("/nonexistent/model.gguf");
        let mtp = from_launch(
            &command(&["-c", "8192", "--spec-type", "mtp"]),
            artifact,
            None,
        );
        let none = from_launch(
            &command(&["-c", "8192", "--spec-type", "none"]),
            artifact,
            None,
        );
        assert!(mtp.label.contains("spec mtp"));
        assert!(none.label.contains("spec none"));
        assert_ne!(mtp.id, none.id);
    }

    #[test]
    fn a_python_launchers_script_is_never_a_label_and_vllms_window_is_its_context() {
        let artifact = Path::new("/nonexistent/model");
        let launcher = "import os, sys
from pathlib import Path
run()";
        let vllm = from_launch(
            &command(&["-c", launcher, "serve", "m", "--max-model-len", "32768"]),
            artifact,
            None,
        );
        assert!(vllm.label.ends_with("· ctx 32768"), "{}", vllm.label);
        let script_only = from_launch(&command(&["-c", launcher]), artifact, None);
        assert!(
            !script_only.label.contains("import"),
            "{}",
            script_only.label
        );
    }

    #[test]
    fn profile_labels_are_bounded_and_safe_before_storage_validation() {
        let artifact = Path::new("/nonexistent/model.gguf");
        let mut command = command(&["-c", "8192", "--spec-type"]);
        command
            .args
            .push(format!("mtp\n\u{1b}[31m{}", "long-value".repeat(300)));
        let descriptor = from_launch(&command, artifact, None);
        assert!(descriptor.label.len() <= 256);
        assert!(!descriptor.label.chars().any(char::is_control));
        assert_eq!(descriptor, from_launch(&command, artifact, None));
    }

    #[test]
    fn profile_separates_context_cache_mtp_threads_and_environment() {
        let base = command(&["-c", "8192"]);
        let artifact = Path::new("/nonexistent/model.gguf");
        let original = from_launch(&base, artifact, None);
        for args in [
            vec!["-c", "16384"],
            vec!["-c", "8192", "-ctv", "q8_0"],
            vec!["-c", "8192", "--spec", "mtp"],
            vec!["-c", "8192", "-t", "8"],
        ] {
            assert_ne!(original.id, from_launch(&command(&args), artifact, None).id);
        }
        let mut changed = base;
        changed
            .env
            .push(("PRIVATE_SETTING".into(), "not-for-persistence".into()));
        let profile = from_launch(&changed, artifact, None);
        assert_ne!(original.id, profile.id);
        let serialized = serde_json::to_string(&profile).unwrap();
        assert!(!serialized.contains("not-for-persistence"));
        assert_eq!(profile.id.len(), 32);
    }

    #[test]
    fn profile_separates_replaced_artifact_without_reading_model_bytes() {
        let temp = crate::testkit::TempDir::new("profile-replaced");
        let artifact = temp.write("model.gguf", "old");
        let command = command(&["-c", "8192"]);
        let before = from_launch(&command, &artifact, None);
        std::fs::write(&artifact, "replacement").unwrap();
        let after = from_launch(&command, &artifact, None);
        assert_ne!(before.id, after.id);
    }

    #[test]
    fn split_artifact_profile_tracks_all_shards_and_ignores_other_files() {
        let temp = crate::testkit::TempDir::new("profile-shards");
        let dir = temp.path();
        let first = temp.write("weights-00001-of-00002.gguf", "first");
        let second = temp.write("weights-00002-of-00002.gguf", "second");
        let command = command(&["-c", "8192"]);
        let before = from_launch(&command, &first, None);
        std::fs::write(dir.join("unrelated.gguf"), "other").unwrap();
        assert_eq!(before, from_launch(&command, &first, None));
        std::fs::write(&second, "replacement").unwrap();
        assert_ne!(before.id, from_launch(&command, &first, None).id);
        // A non-shard artifact retains its existing identity representation.
        assert_eq!(
            artifact_identity(&dir.join("unrelated.gguf")),
            file_identity(&dir.join("unrelated.gguf"))
        );
    }

    #[test]
    fn artifact_bytes_sums_shards_and_directories_and_refuses_a_partial_answer() {
        let temp = crate::testkit::TempDir::new("artifact-bytes");
        let dir = temp.path();
        std::fs::create_dir_all(dir.join("pack/inner")).unwrap();
        // One file.
        std::fs::write(dir.join("one.gguf"), vec![0_u8; 10]).unwrap();
        assert_eq!(artifact_bytes(&dir.join("one.gguf")), Some(10));
        // Every shard of a split GGUF counts, whichever shard is named.
        std::fs::write(dir.join("big-00001-of-00002.gguf"), vec![0_u8; 100]).unwrap();
        std::fs::write(dir.join("big-00002-of-00002.gguf"), vec![0_u8; 20]).unwrap();
        assert_eq!(
            artifact_bytes(&dir.join("big-00001-of-00002.gguf")),
            Some(120)
        );
        // A shard that is not there makes the size unknown, not smaller.
        std::fs::remove_file(dir.join("big-00002-of-00002.gguf")).unwrap();
        assert_eq!(artifact_bytes(&dir.join("big-00001-of-00002.gguf")), None);
        // A directory: its files and the files one and two levels down.
        std::fs::write(dir.join("pack/a.bin"), vec![0_u8; 5]).unwrap();
        std::fs::write(dir.join("pack/inner/b.bin"), vec![0_u8; 7]).unwrap();
        assert_eq!(artifact_bytes(&dir.join("pack")), Some(12));
        // A snapshot directory of links to blobs counts the blobs; a dangling link is a part
        // that is missing. Creating a symlink needs a privilege on Windows.
        #[cfg(unix)]
        {
            std::fs::create_dir_all(dir.join("blobs")).unwrap();
            std::fs::create_dir_all(dir.join("snapshot")).unwrap();
            std::fs::write(dir.join("blobs/aaa"), vec![0_u8; 40]).unwrap();
            std::os::unix::fs::symlink(dir.join("blobs/aaa"), dir.join("snapshot/model.bin"))
                .unwrap();
            assert_eq!(artifact_bytes(&dir.join("snapshot")), Some(40));
            std::os::unix::fs::symlink(dir.join("blobs/gone"), dir.join("snapshot/lost.bin"))
                .unwrap();
            assert_eq!(artifact_bytes(&dir.join("snapshot")), None);
        }
        // Nothing at all is no size.
        assert_eq!(artifact_bytes(&dir.join("absent.gguf")), None);
    }

    #[test]
    fn offloads_weights_reads_the_launch_args_of_a_llama_cpp_profile() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        let llama = BackendKind::LlamaCpp;
        for (name, launch, offloads) in [
            // Everything on the card: all layers (99 means all for this synthetic model), auto-fit off.
            ("ngl 99", args(&["-ngl", "99"]), false),
            ("ngl all", args(&["-ngl", "all", "-fit", "off"]), false),
            ("long form", args(&["--n-gpu-layers=99"]), false),
            (
                "all of them, past 99",
                args(&["--gpu-layers", "120"]),
                false,
            ),
            ("old -1", args(&["-ngl", "-1"]), false),
            ("fit off", args(&["-fit", "off", "-fa", "on"]), false),
            ("fit off, long", args(&["--fit=off"]), false),
            // Experts or layers in system RAM.
            ("cpu-moe", args(&["-ngl", "99", "--cpu-moe"]), true),
            ("cpu-moe short", args(&["-cmoe"]), true),
            (
                "n-cpu-moe",
                args(&["-ngl", "all", "--n-cpu-moe", "34"]),
                true,
            ),
            ("n-cpu-moe inline", args(&["--n-cpu-moe=8"]), true),
            (
                "override tensor",
                args(&["-ngl", "all", "-ot", "per_layer_token_embd=CPU"]),
                true,
            ),
            (
                "override tensor, long",
                args(&["-ngl", "99", "--override-tensor", "exps=CPU"]),
                true,
            ),
            ("some layers", args(&["-ngl", "20"]), true),
            ("auto layers", args(&["-ngl", "auto"]), false),
            // The engine's own fit decides the layer count, and fills the card first
            // (`WeightPlacement::AutoFit`): not an offload the arguments state.
            (
                "auto-fit by default",
                args(&["-fa", "on", "--parallel", "1"]),
                false,
            ),
            ("auto-fit asked for", args(&["--fit", "on"]), false),
            ("no arguments at all", args(&[]), false),
            // A repeated option is applied last, as a server reads its arguments: a row's and a
            // preset's layer count, a layer count and its long spelling, a repeated `-fit`.
            (
                "preset offloads over the row",
                args(&["-ngl", "99", "-ngl", "20"]),
                true,
            ),
            (
                "preset keeps all over the row",
                args(&["-ngl", "20", "-ngl", "99"]),
                false,
            ),
            (
                "long spelling repeats the short one",
                args(&["-ngl", "20", "--gpu-layers=99"]),
                false,
            ),
            (
                "fit turned back on",
                args(&["-fit", "off", "--fit", "on"]),
                false,
            ),
            (
                "fit turned off again",
                args(&["--fit", "on", "-fit", "off"]),
                false,
            ),
            (
                "a later -ngl beats an earlier -fit",
                args(&["-fit", "off", "-ngl", "20"]),
                true,
            ),
        ] {
            assert_eq!(offloads_weights(llama, &launch), offloads, "{name}");
        }
        // The other engines keep their weights on the card, and say nothing about it.
        for kind in [
            BackendKind::NInfer,
            BackendKind::Vllm,
            BackendKind::FreeToken,
        ] {
            assert!(!offloads_weights(kind, &args(&["--fa", "on"])), "{kind:?}");
        }
        assert!(offloads_weights(BackendKind::NInfer, &args(&["--cpu-moe"])));
    }

    #[cfg(unix)]
    #[test]
    fn file_identity_survives_ctime_bumps_and_tracks_size_and_mtime() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let temp = crate::testkit::TempDir::new("profile-identity");
        let artifact = temp.write("model.gguf", "weights");
        let original = file_identity(&artifact);
        assert_eq!(original, file_identity(&artifact));

        // A chmod changes ctime and nothing else; prove the bump happened so
        // the assertion below is not vacuous on a coarse filesystem clock.
        let before = std::fs::metadata(&artifact).unwrap();
        let mut changed = false;
        for attempt in 0..50u32 {
            let mode = if attempt % 2 == 0 { 0o640 } else { 0o644 };
            std::fs::set_permissions(&artifact, std::fs::Permissions::from_mode(mode)).unwrap();
            let after = std::fs::metadata(&artifact).unwrap();
            if (after.ctime(), after.ctime_nsec()) != (before.ctime(), before.ctime_nsec()) {
                changed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            changed,
            "chmod must bump ctime for this test to mean anything"
        );
        assert_eq!(
            original,
            file_identity(&artifact),
            "a ctime-only change keeps the identity"
        );

        // Same size, different mtime: content may differ.
        let file = std::fs::File::options()
            .write(true)
            .open(&artifact)
            .unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        let touched = file_identity(&artifact);
        assert_ne!(
            original, touched,
            "a modified time change alters the identity"
        );

        // Different size.
        std::fs::write(&artifact, "different weights").unwrap();
        assert_ne!(
            touched,
            file_identity(&artifact),
            "a size change alters the identity"
        );
    }

    #[test]
    fn profile_tracks_replacement_of_effective_adapter_weights() {
        let temp = crate::testkit::TempDir::new("profile-adapter");
        let artifact = temp.write("adapter.gguf", "initial adapter");
        let command = command(&["--lora", artifact.to_str().unwrap()]);
        let before = from_launch(&command, Path::new("/missing/model.gguf"), None);
        std::fs::write(&artifact, "replacement adapter").unwrap();
        assert_ne!(
            before.id,
            from_launch(&command, Path::new("/missing/model.gguf"), None).id
        );
    }

    /// The profile id of `backend` launching with `--expert-profile <profile>` and nothing else.
    fn expert_profile_id(backend: BackendKind, profile: &Path) -> String {
        let mut launch = command(&["--expert-profile", profile.to_str().unwrap()]);
        launch.backend = backend;
        from_launch(&launch, Path::new("/missing/model.gguf"), None).id
    }

    #[test]
    fn a_profile_file_the_backend_rewrites_is_not_weight_identity() {
        let temp = crate::testkit::TempDir::new("profile-rewritten");
        let profile = temp.write("profile.experts", "learned counts");
        let learned = expert_profile_id(BackendKind::PolyStrata, &profile);
        let shipped = expert_profile_id(BackendKind::Strata, &profile);

        // The engine flushes new counts on stop: another size and another mtime.
        std::fs::write(&profile, "learned counts, grown by a session").unwrap();
        let file = std::fs::File::options().write(true).open(&profile).unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);

        assert_eq!(
            learned,
            expert_profile_id(BackendKind::PolyStrata, &profile),
            "a rewritten learned profile must not make a new model profile"
        );
        // Control: Strata's `--expert-profile` is the shipped file, which is a weight.
        assert_ne!(
            shipped,
            expert_profile_id(BackendKind::Strata, &profile),
            "a replaced shipped profile still changes the profile id"
        );
    }

    #[test]
    fn freetoken_profile_keeps_serving_identity_out_and_tuning_in() {
        let artifact = Path::new("/nonexistent/model.ftw");
        let mut base = command(&[
            "--model",
            "/nonexistent/model.ftw",
            "--served-model-name",
            "inference-brain",
            "--host",
            "127.0.0.1",
            "--port",
            "18081",
            "--max-seq-len-override",
            "262144",
            "--num-tokens",
            "262144",
            "--max-prefill-length",
            "16384",
            "--moe-cache-size",
            "2048",
            "--quant-backend",
            "moe.nvfp4=b12x",
            "--ple-backend",
            "disk",
            "--moe-strategy",
            "offload",
            "--memory-ratio",
            "0.85",
            "--max-running-requests",
            "1",
        ]);
        base.backend = BackendKind::FreeToken;
        let original = from_launch(&base, artifact, None);
        assert!(original.label.contains("ctx 262144"), "{}", original.label);

        let mut different_serving_identity = base.clone();
        for (option, value) in [
            ("--served-model-name", "other"),
            ("--host", "localhost"),
            ("--port", "19000"),
        ] {
            let index = different_serving_identity
                .args
                .iter()
                .position(|arg| arg == option)
                .unwrap();
            different_serving_identity.args[index + 1] = value.to_string();
        }
        assert_eq!(
            original,
            from_launch(&different_serving_identity, artifact, None)
        );

        for option in [
            "--max-seq-len-override",
            "--num-tokens",
            "--max-prefill-length",
            "--moe-cache-size",
            "--quant-backend",
            "--ple-backend",
            "--moe-strategy",
            "--memory-ratio",
            "--max-running-requests",
        ] {
            let mut changed = base.clone();
            let index = changed.args.iter().position(|arg| arg == option).unwrap();
            changed.args[index + 1].push_str("-changed");
            assert_ne!(
                original.id,
                from_launch(&changed, artifact, None).id,
                "{option} must affect performance identity"
            );
        }
    }
}
