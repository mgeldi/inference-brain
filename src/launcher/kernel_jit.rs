//! The kernel-build precondition of an engine (`capabilities().kernel_jit`): which of its tools
//! this machine lacks, and the doctor's note about it.
//!
//! The lookup reads paths and the environment and starts nothing. A tool whose place cannot be
//! ruled out (a variable names it, or a launcher the check does not run may supply it) is
//! unknown, and an unknown tool is never reported as missing. The note is information: models
//! whose kernels are prebuilt start without the tools.
//!
//! [`check`] refuses a start that is certain to fail: the model needs a kernel the engine's
//! prebuilt cache lacks and the engine cannot build it, because a tool is certainly missing or
//! the row turns the build off. Any unknown (no `config.json`, an architecture or engine version
//! the rule is not confirmed for, a cache that cannot be listed) lets the start go on.

use crate::backend_kind::BackendKind;
use crate::backend_kind::kernel_jit::{JitTool, KernelCache, KernelJit};
use crate::launch::{LaunchCommand, LaunchError};
use crate::platform::exec::{find_executable_on_path, is_executable_file};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The labels of the tools of `need` that are certainly not on this machine.
pub(crate) fn missing_tools(
    need: &KernelJit,
    var: &impl Fn(&str) -> Option<OsString>,
) -> Vec<&'static str> {
    need.tools
        .iter()
        .filter(|tool| is_absent(tool, var))
        .map(|tool| tool.label)
        .collect()
}

fn is_absent(tool: &JitTool, var: &impl Fn(&str) -> Option<OsString>) -> bool {
    let set = |name: &&str| var(name).is_some_and(|value| !value.is_empty());
    let file = format!("{}{}", tool.program, std::env::consts::EXE_SUFFIX);
    let homes = tool
        .home_vars
        .iter()
        .filter_map(|name| var(name))
        .map(|home| PathBuf::from(home).join("bin"));
    let installed = tool.install_parent.iter().flat_map(|(name, folder)| {
        let parent = var(name).map(|root| PathBuf::from(root).join(folder));
        let versions = parent.and_then(|parent| std::fs::read_dir(parent).ok());
        versions
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|version| version.path().join("bin"))
    });
    let found = homes
        .chain(installed)
        .any(|directory| is_executable_file(&directory.join(&file)))
        || find_executable_on_path(OsStr::new(&file), var("PATH").as_deref()).is_some();
    let launcher = tool.launcher.is_some_and(|(name, path)| {
        var(name).is_some_and(|root| PathBuf::from(root).join(path).exists())
    });
    !(found || launcher || tool.program_vars.iter().any(set))
}

/// The doctor's note when `kind` has a kernel build fallback and tools of it are missing.
pub(crate) fn note(kind: BackendKind, var: &impl Fn(&str) -> Option<OsString>) -> Option<String> {
    let missing = missing_tools(kind.capabilities().kernel_jit?, var);
    (!missing.is_empty()).then(|| {
        format!(
            "{}: a kernel its prebuilt cache lacks is built with tools not found on this \
             machine ({}). Models whose kernels are prebuilt start without them; any other \
             model needs them to start",
            kind.as_str(),
            missing.join(", ")
        )
    })
}

/// The kernels `config` needs that `cached` lacks; `None` when the rule is not confirmed for it.
fn absent_kernels(
    cache: &KernelCache,
    config: &serde_json::Value,
    cached: &HashSet<String>,
) -> Option<Vec<String>> {
    let text = |key: &str| config.get(key)?.as_str();
    let architecture = config.get("architectures")?.get(0)?.as_str()?;
    if !cache.architectures.contains(&architecture) || !cache.dtypes.contains(&text("torch_dtype")?)
    {
        return None;
    }
    let needed = cache
        .kernels
        .iter()
        .map(|family| family.name(config))
        .collect::<Option<Vec<_>>>()?;
    Some(
        needed
            .into_iter()
            .filter(|name| !cached.contains(name))
            .collect(),
    )
}

/// Refuses a launch whose model needs a kernel that the engine can be certain not to have.
pub(crate) fn check(command: &LaunchCommand) -> Result<(), LaunchError> {
    let process = |name: &str| std::env::var_os(name);
    let need = command.backend.capabilities().kernel_jit;
    need.and_then(|need| refusal(need, command, &process))
        .map_or(Ok(()), Err)
}

/// Whether `value` turns a switch of the engine on, as its `_env_enabled` reads it: `1`, `true`,
/// `yes` or `on`, in any case, around any white space.
fn enabled(value: Option<OsString>) -> bool {
    value.is_some_and(|value| {
        let value = value.to_string_lossy().trim().to_lowercase();
        ["1", "true", "yes", "on"].contains(&value.as_str())
    })
}

/// `command`'s refusal. The tools and switches are read as the engine will see them: the row's
/// environment first, then `process`'s.
fn refusal(
    need: &'static KernelJit,
    command: &LaunchCommand,
    process: &impl Fn(&str) -> Option<OsString>,
) -> Option<LaunchError> {
    let var = |name: &str| {
        let row = command.env.iter().rev().find(|(key, _)| key == name);
        row.map(|(_, value)| OsString::from(value))
            .or_else(|| process(name))
    };
    let cache = need.cache?;
    let replaced = cache
        .replaced_by
        .iter()
        .any(|name| var(name).is_some_and(|value| !value.is_empty()));
    let widened = command.args.iter().any(|arg| {
        cache.width_options.iter().any(|option| {
            let rest = arg.strip_prefix(option);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        })
    });
    if replaced || widened {
        return None;
    }
    let model = command
        .backend
        .spec()
        .artifacts
        .model_artifact(&command.args)
        .ok()??;
    let config = std::fs::read(Path::new(model).join("config.json")).ok()?;
    let packages = command.program.parent()?.join(cache.site_packages);
    if !cache.pins.iter().any(|pin| packages.join(pin).is_dir()) {
        return None;
    }
    let directory = packages.join(cache.dir);
    let cached: HashSet<String> = std::fs::read_dir(&directory)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let missing = absent_kernels(cache, &serde_json::from_slice(&config).ok()?, &cached)?;
    let jit_off = enabled(var(need.disable_env));
    let certain = !cached.is_empty() && !missing.is_empty();
    (certain && (jit_off || !missing_tools(need, &var).is_empty())).then(|| {
        LaunchError::KernelsNotCached {
            model: command.model_key.clone(),
            missing,
            need,
            jit_off,
            cache: directory,
        }
    })
}

#[cfg(all(test, windows))]
mod validate_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::kernel_jit::KernelFamily;
    use crate::testkit::TempDir;
    use crate::units::Port;
    use std::collections::HashMap;

    fn tool_file(root: &Path, relative: &str, program: &str) {
        let directory = root.join(relative);
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join(format!("{program}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&file, b"").unwrap();
        // The lookup accepts a tool only when it can run, which on Unix means the execute bit.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    const NEED: KernelJit = KernelJit {
        tools: &[
            JitTool {
                label: "nvcc",
                program: "nvcc",
                home_vars: &["CUDA_HOME"],
                install_parent: Some(("Root", "cuda")),
                program_vars: &[],
                launcher: None,
            },
            JitTool {
                label: "cl",
                program: "cl",
                home_vars: &[],
                install_parent: None,
                program_vars: &["CXX"],
                launcher: Some(("Root", "vswhere")),
            },
        ],
        install_hint: "",
        disable_env: "",
        cache: None,
    };

    fn missing(env: &[(&str, &OsStr)]) -> Vec<&'static str> {
        let env: HashMap<_, _> = env.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        missing_tools(&NEED, &|name| env.get(name).cloned())
    }

    #[test]
    fn nothing_found_reports_every_tool() {
        assert_eq!(missing(&[]), ["nvcc", "cl"]);
    }

    #[test]
    fn a_home_a_default_folder_or_path_finds_nvcc() {
        let root = TempDir::new("kernel-jit");
        tool_file(root.path(), "home/bin", "nvcc");
        let home = root.path().join("home");
        assert_eq!(missing(&[("CUDA_HOME", home.as_os_str())]), ["cl"]);
        let bin = home.join("bin");
        assert_eq!(missing(&[("PATH", bin.as_os_str())]), ["cl"]);
        tool_file(root.path(), "cuda/v13.0/bin", "nvcc");
        assert_eq!(missing(&[("Root", root.path().as_os_str())]), ["cl"]);
    }

    #[test]
    fn a_complete_toolchain_reports_nothing() {
        let root = TempDir::new("kernel-jit");
        tool_file(root.path(), "bin", "nvcc");
        tool_file(root.path(), "bin", "cl");
        let bin = root.path().join("bin");
        assert!(missing(&[("PATH", bin.as_os_str())]).is_empty());
    }

    #[test]
    fn a_tool_that_may_come_from_elsewhere_is_unknown_not_missing() {
        let root = TempDir::new("kernel-jit");
        assert_eq!(missing(&[("CXX", OsStr::new("cl"))]), ["nvcc"]);
        std::fs::write(root.path().join("vswhere"), b"").unwrap();
        assert_eq!(missing(&[("Root", root.path().as_os_str())]), ["nvcc"]);
    }

    #[test]
    fn only_an_engine_with_a_fallback_has_a_note() {
        let nothing = |_: &str| None;
        assert_eq!(note(BackendKind::LlamaCpp, &nothing), None);
        let text = note(BackendKind::FreeToken, &nothing);
        // The tools of the other platforms are not established: nothing is said there.
        assert_eq!(text.is_some(), cfg!(windows), "{text:?}");
    }

    const CACHE: KernelCache = KernelCache {
        site_packages: "Lib/site-packages",
        pins: &["pin.dist-info"],
        dir: "cache",
        architectures: &["Qwen3ForCausalLM"],
        dtypes: &["bfloat16"],
        kernels: &[KernelFamily::Index, KernelFamily::Store],
        replaced_by: &["CACHE_DIR"],
        width_options: &["--dtype", "--tp-size"],
    };
    const JIT: KernelJit = KernelJit {
        tools: NEED.tools,
        install_hint: "the toolkit",
        disable_env: "OFF",
        cache: Some(&CACHE),
    };
    const INDEX_06B: &str = "freetoken__index_2048_4_128_1_false";
    const STORE: &str = "freetoken__store_2048_128_1_false";

    fn config(hidden: u64) -> String {
        format!(
            r#"{{"architectures":["Qwen3ForCausalLM"],"torch_dtype":"bfloat16","hidden_size":{hidden},
            "num_key_value_heads":8,"head_dim":128}}"#
        )
    }

    /// An install holding `cached` kernels and a model with `config.json` text `config`.
    fn launch(cached: &[&str], config: &str, env: &[(&str, &str)]) -> (TempDir, LaunchCommand) {
        let root = TempDir::new("kernel-jit-launch");
        let packages = root.join("python/Lib/site-packages");
        std::fs::create_dir_all(packages.join("pin.dist-info")).unwrap();
        std::fs::create_dir_all(packages.join("cache")).unwrap();
        for name in cached {
            std::fs::create_dir(packages.join("cache").join(name)).unwrap();
        }
        std::fs::create_dir(root.join("model")).unwrap();
        std::fs::write(root.join("model/config.json"), config).unwrap();
        let command = LaunchCommand {
            program: root.join("python/python.exe"),
            args: vec![
                "--model".to_owned(),
                root.join("model").display().to_string(),
            ],
            env: env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            model_key: "m".to_owned(),
            port: Port::from(8081),
            backend: BackendKind::FreeToken,
            backend_label: String::new(),
        };
        (root, command)
    }

    fn refused(command: &LaunchCommand, env: &[(&str, &OsStr)]) -> Option<LaunchError> {
        let env: HashMap<_, _> = env.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        refusal(&JIT, command, &|name| env.get(name).cloned())
    }

    #[test]
    fn the_names_of_the_observed_models_are_computed() {
        let names = |hidden| {
            let config = serde_json::from_str(&config(hidden)).unwrap();
            CACHE
                .kernels
                .iter()
                .map(|family| family.name(&config))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(1024),
            [Some(INDEX_06B.to_owned()), Some(STORE.to_owned())]
        );
        let four_b = names(2560);
        assert_eq!(
            four_b[0].as_deref(),
            Some("freetoken__index_5120_2_128_1_false")
        );
    }

    #[test]
    fn a_missing_kernel_without_a_toolchain_or_with_the_build_off_is_refused() {
        let (_root, command) = launch(&[STORE], &config(1024), &[]);
        let error = refused(&command, &[]).unwrap();
        assert_eq!(error.code(), "kernels_not_cached");
        assert!(error.to_string().contains(INDEX_06B), "{error}");
        let (_root, off) = launch(&[STORE], &config(1024), &[("OFF", "1")]);
        let home = TempDir::new("kernel-jit-tools");
        tool_file(home.path(), "bin", "nvcc");
        tool_file(home.path(), "bin", "cl");
        let path = home.join("bin");
        let tools = [("PATH", path.as_os_str())];
        assert!(
            refused(&command, &tools).is_none(),
            "a complete toolchain lifts the block"
        );
        assert!(
            refused(&off, &tools).is_some(),
            "the build is off whatever the tools are"
        );
    }

    #[test]
    fn a_covered_model_and_every_unknown_start() {
        let (_root, covered) = launch(&[STORE, INDEX_06B], &config(1024), &[("OFF", "1")]);
        assert!(refused(&covered, &[]).is_none());
        for text in [
            "not json",
            &config(1024).replace("Qwen3ForCausalLM", "Other"),
            &config(1024).replace("bfloat16", "float32"),
            &config(1024).replace(r#","head_dim":128"#, ""),
        ] {
            let (_root, unknown) = launch(&[STORE], text, &[]);
            assert!(refused(&unknown, &[]).is_none(), "{text}");
        }
        let (root, drifted) = launch(&[STORE], &config(1024), &[]);
        std::fs::remove_dir(root.join("python/Lib/site-packages/pin.dist-info")).unwrap();
        assert!(refused(&drifted, &[]).is_none(), "another engine version");
        let (root, unlisted) = launch(&[STORE], &config(1024), &[]);
        std::fs::remove_dir_all(root.join("python/Lib/site-packages/cache")).unwrap();
        assert!(
            refused(&unlisted, &[]).is_none(),
            "a cache that cannot be listed"
        );
        let (_root, other) = launch(&[], &config(1024), &[]);
        let other = LaunchCommand {
            backend: BackendKind::LlamaCpp,
            ..other
        };
        assert!(check(&other).is_ok(), "an engine without a build fallback");
    }

    #[test]
    fn the_cause_decides_the_code_and_only_the_engines_values_switch_the_build_off() {
        let (_root, command) = launch(&[STORE], &config(1024), &[]);
        assert_eq!(refused(&command, &[]).unwrap().code(), "kernels_not_cached");
        let (_root, off) = launch(&[STORE], &config(1024), &[("OFF", " Yes ")]);
        assert_eq!(refused(&off, &[]).unwrap().code(), "kernels_jit_off");
        let tools = TempDir::new("kernel-jit-tools");
        tool_file(tools.path(), "bin", "nvcc");
        tool_file(tools.path(), "bin", "cl");
        let path = tools.join("bin");
        for value in ["0", "false", "no", "off", ""] {
            let (_root, other) = launch(&[STORE], &config(1024), &[("OFF", value)]);
            assert!(
                refused(&other, &[("PATH", path.as_os_str())]).is_none(),
                "{value}"
            );
        }
    }

    #[test]
    fn an_empty_cache_a_replaced_cache_or_a_changed_width_is_unknown() {
        let (_root, empty) = launch(&[], &config(1024), &[]);
        assert!(refused(&empty, &[]).is_none(), "an empty listing");
        let (_root, row_env) = launch(&[STORE], &config(1024), &[("CACHE_DIR", "x")]);
        assert!(
            refused(&row_env, &[]).is_none(),
            "the row replaces the cache"
        );
        let (_root, command) = launch(&[STORE], &config(1024), &[]);
        let process = [("CACHE_DIR", OsStr::new("x"))];
        assert!(refused(&command, &process).is_none(), "the process does");
        for extra in [vec!["--dtype", "float32"], vec!["--tp-size=2"]] {
            let mut wide = command.clone();
            wide.args.extend(extra.iter().map(|arg| (*arg).to_owned()));
            assert!(refused(&wide, &[]).is_none(), "{extra:?}");
        }
    }

    #[test]
    fn the_rows_environment_supplies_the_tools() {
        let tools = TempDir::new("kernel-jit-tools");
        tool_file(tools.path(), "bin", "nvcc");
        let home = tools.path().display().to_string();
        let env = [("CUDA_HOME", home.as_str()), ("CXX", "cl")];
        let (_root, command) = launch(&[STORE], &config(1024), &env);
        assert!(refused(&command, &[]).is_none());
    }
}
