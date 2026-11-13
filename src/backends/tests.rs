//! Characterization of the six command builders: for a fixture model with defaults and with
//! explicit options at every level (model, preset, request), the whole `LaunchCommand` each
//! adapter assembles. The expected values were captured from the builders before their shared
//! steps moved into `backends::common`; launch arguments are the wire contract with the real
//! servers, so these tests pin every argument, its order and its absence.

use crate::backend_kind::BackendKind;
use crate::config::{BackendRuntime, Config, ModelConfig, parse_config};
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use crate::testkit::isolate_cache_dirs;
use crate::units::Port;

pub(crate) mod adapter_resolution;
mod current_slots_path;
mod errors;
#[cfg(all(unix, target_arch = "x86_64"))]
mod freetoken_gpu_identity;
mod freetoken_knobs;
mod host_threads;
#[cfg(all(unix, target_arch = "x86_64"))]
mod identity_goldens;
mod knob_readings;
mod launch_plan;
mod llama_builds;
mod llama_knobs;
mod llama_render;
mod ninfer_knobs;
#[cfg(all(unix, target_arch = "x86_64"))]
mod plan_cache_identity;
#[cfg(all(unix, target_arch = "x86_64"))]
mod plan_identity;
mod polystrata_knobs;
mod strata_follow_memory;
mod strata_knobs;
mod strata_memory_thinking;
mod strata_render;
mod typed_paths;
mod typed_precedence;
mod typed_preserve;
mod typed_render;
mod vllm_hub_copy;
mod vllm_precedence;
mod vllm_request_field;
mod vllm_tools;

type Case = (&'static str, Result<LaunchCommand, LaunchError>);

/// A route from a catalog and a request to a command.
type Build = fn(&Config, &LaunchRequest) -> Result<LaunchCommand, LaunchError>;

fn request(model: &str, preset: &str, port: Option<u16>, extra: &[&str]) -> LaunchRequest {
    LaunchRequest {
        model: model.into(),
        preset: preset.into(),
        port: port.map(Port::from),
        extra_args: extra.iter().map(ToString::to_string).collect(),
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

fn catalog(root: &TempDir) -> Config {
    let mut config = parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, root);
    // The thread counts the adapter wrote for every machine before they were host settings: the
    // pinned commands and the identities taken from them keep `-t 15 -tb 15`.
    config.host.threads = Some(15);
    config.host.threads_batch = Some(15);
    config
}

fn model_mut<'a>(config: &'a mut Config, key: &str) -> &'a mut ModelConfig {
    config.models.iter_mut().find(|m| m.key == key).unwrap()
}

fn llama_cpp_cases(root: &TempDir, build: Build) -> Vec<Case> {
    let key = "llama-test";
    let config = catalog(root);
    let mut cases: Vec<Case> = vec![
        (
            "llama defaults",
            build(&config, &request(key, "balanced", None, &[])),
        ),
        (
            "llama preset with context, explicit port and request options",
            build(
                &config,
                &request(
                    key,
                    "fast",
                    Some(18080),
                    &[
                        "--reasoning",
                        "off",
                        "--temp",
                        "0.3",
                        "-t",
                        "8",
                        "-tb",
                        "6",
                        "-c",
                        "4096",
                    ],
                ),
            ),
        ),
    ];
    let mut owned = catalog(root);
    model_mut(&mut owned, key).args.extend(strings(&[
        "--port",
        "7777",
        "--slot-save-path",
        "/synthetic/slots",
    ]));
    cases.push((
        "llama model owns its port and slot path",
        build(&owned, &request(key, "balanced", Some(18080), &[])),
    ));
    let mut uncached = catalog(root);
    uncached.settings.prompt_cache = false;
    cases.push((
        "llama prompt cache off",
        build(&uncached, &request(key, "fast", None, &["--parallel", "2"])),
    ));
    let mut mmproj = catalog(root);
    model_mut(&mut mmproj, key).mmproj = Some("vision/mmproj.gguf".into());
    mmproj
        .presets
        .insert("ctx".into(), strings(&["--ctx-size=32768", "-ngl", "99"]));
    cases.push((
        "llama vision and preset context",
        build(&mmproj, &request(key, "ctx", None, &["--port=9000"])),
    ));
    let mut environment = catalog(root);
    model_mut(&mut environment, key).env = notes();
    cases.push((
        "llama model environment",
        build(&environment, &request(key, "balanced", None, &[])),
    ));
    cases
}

/// The environment of a model, in the order its catalog lists it.
fn notes() -> Vec<(String, String)> {
    vec![
        ("MODEL_NOTE_B".into(), "second".into()),
        ("MODEL_NOTE_A".into(), "first".into()),
    ]
}

fn vllm_cases(root: &TempDir, build: Build) -> Vec<Case> {
    let key = "vllm-test";
    let config = catalog(root);
    let mut cases: Vec<Case> = vec![(
        "vllm defaults",
        build(&config, &request(key, "balanced", None, &[])),
    )];
    let mut explicit = catalog(root);
    model_mut(&mut explicit, key).alias = "vllm-a, vllm-b,".into();
    model_mut(&mut explicit, key).args = strings(&["--dtype", "bfloat16"]);
    explicit
        .presets
        .insert("ctx".into(), strings(&["--ctx-size=8192"]));
    cases.push((
        "vllm aliases, preset context, request options",
        build(
            &explicit,
            &request(key, "ctx", Some(18084), &["--tensor-parallel-size", "2"]),
        ),
    ));
    let mut owned = catalog(root);
    model_mut(&mut owned, key).args = strings(&[
        "--host",
        "0.0.0.0",
        "--served-model-name",
        "custom",
        "--max-model-len=2048",
    ]);
    cases.push((
        "vllm model owns host, name and length",
        build(&owned, &request(key, "balanced", None, &["--port", "9001"])),
    ));
    let mut file = catalog(root);
    model_mut(&mut file, key).model_ref = None;
    cases.push((
        "vllm weights from the model directory",
        build(&file, &request(key, "balanced", Some(18085), &[])),
    ));
    let mut environment = catalog(root);
    model_mut(&mut environment, key).env = notes();
    cases.push((
        "vllm model environment",
        build(&environment, &request(key, "balanced", None, &[])),
    ));
    cases
}

fn ninfer_cases(root: &TempDir, build: Build) -> Vec<Case> {
    let key = "ninfer-test";
    let config = catalog(root);
    let mut cases: Vec<Case> = vec![(
        "ninfer defaults",
        build(&config, &request(key, "balanced", None, &[])),
    )];
    let mut explicit = catalog(root);
    model_mut(&mut explicit, key).alias = " ,ninfer-a,ninfer-b".into();
    model_mut(&mut explicit, key).served_model_id = Some(" served-id ".into());
    model_mut(&mut explicit, key).args = strings(&[
        "--max-context",
        "2048",
        "--kv-capacity=4096",
        "--profile",
        "fast",
    ]);
    explicit.presets.insert(
        "ni".into(),
        strings(&["--kv-capacity", "auto", "--chunk", "4096"]),
    );
    cases.push((
        "ninfer options at every level",
        build(
            &explicit,
            &request(key, "ni", Some(18086), &["--max-context=3072", "--verbose"]),
        ),
    ));
    let mut capacity = catalog(root);
    capacity
        .presets
        .insert("cap".into(), strings(&["--kv-capacity", "9000"]));
    cases.push((
        "ninfer explicit capacity",
        build(&capacity, &request(key, "cap", None, &[])),
    ));
    let mut environment = catalog(root);
    model_mut(&mut environment, key).env = notes();
    cases.push((
        "ninfer model environment",
        build(&environment, &request(key, "balanced", None, &[])),
    ));
    cases
}

fn freetoken_cases(root: &TempDir, build: Build) -> Vec<Case> {
    let key = "freetoken-test";
    let config = catalog(root);
    let mut cases: Vec<Case> = vec![(
        "freetoken defaults",
        build(&config, &request(key, "balanced", None, &[])),
    )];
    let mut explicit = catalog(root);
    model_mut(&mut explicit, key).alias = "ft-a, ft-b".into();
    model_mut(&mut explicit, key).served_model_id = Some("ft-served".into());
    model_mut(&mut explicit, key).args = strings(&["--seed", "1"]);
    model_mut(&mut explicit, key).env = vec![("FT_MODE".into(), "fast".into())];
    explicit
        .presets
        .insert("ft".into(), strings(&["--max-batch=4"]));
    cases.push((
        "freetoken options at every level",
        build(
            &explicit,
            &request(key, "ft", Some(18087), &["--log-level", "debug"]),
        ),
    ));
    cases
}

/// A Strata runtime under `root`, as the Strata tests build one.
fn strata_config(root: &TempDir) -> Config {
    let mut config = catalog(root);
    config.backends.get_mut("llama-cpp").unwrap().program = "/usr/bin/python3".into();
    crate::backends::strata::install_test_runtime(&mut config, "llama-test", &root.join("runtime"));
    config
}

fn strata_cases(root: &TempDir, build: Build) -> Vec<Case> {
    let key = "llama-test";
    let config = strata_config(root);
    let mut cases: Vec<Case> = vec![(
        "strata defaults",
        build(&config, &request(key, "balanced", Some(18082), &[])),
    )];
    let mut explicit = strata_config(root);
    explicit.settings.prompt_cache = false;
    model_mut(&mut explicit, key).env = vec![
        ("STRATA_SIDE_MIXER".into(), "1".into()),
        ("STRATA_NO_PRESET".into(), "0".into()),
    ];
    explicit.presets.insert(
        "tuned".into(),
        strings(&["--temperature", "0.5", "--spec=2"]),
    );
    cases.push((
        "strata coder profile, options at every level, cache off",
        build(
            &explicit,
            &request(
                key,
                "tuned",
                None,
                &[
                    "--expert-profile-kind=coder",
                    "--top-k",
                    "32",
                    "--prefill=auto",
                ],
            ),
        ),
    ));
    let mut text = strata_config(root);
    let model = model_mut(&mut text, key);
    model
        .args
        .retain(|arg| arg != "--vision" && arg != "--image-max-tokens" && arg != "1024");
    model.mmproj = None;
    cases.push((
        "strata without vision",
        build(
            &text,
            &request(key, "balanced", Some(18083), &["--vram-reserve-mib", "512"]),
        ),
    ));
    cases
}

fn polystrata_config(root: &TempDir) -> Config {
    let mut config =
        parse_config(include_str!("../../tests/fixtures/polystrata-catalog.toml")).unwrap();
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, root);
    let runtime: &mut BackendRuntime = config.backends.get_mut("polystrata").unwrap();
    runtime.runtime_dir = Some(root.join("runtime"));
    let model_dir = config.settings.model_dir.display().to_string();
    for arg in &mut model_mut(&mut config, "polystrata-test").args {
        *arg = arg.replace("${model_dir}", &model_dir);
    }
    config
}

fn polystrata_cases(root: &TempDir, build: Build) -> Vec<Case> {
    let key = "polystrata-test";
    let config = polystrata_config(root);
    let mut cases: Vec<Case> = vec![(
        "polystrata defaults",
        build(&config, &request(key, "balanced", Some(18083), &[])),
    )];
    let mut explicit = polystrata_config(root);
    model_mut(&mut explicit, key).env = vec![("POLY_NOTE".into(), "x".into())];
    explicit
        .presets
        .insert("tuned".into(), strings(&["--threads", "8", "--window=4"]));
    cases.push((
        "polystrata options at every level",
        build(
            &explicit,
            &request(
                key,
                "tuned",
                None,
                &[
                    "--expert-profile-seed=/synthetic/seed.txt",
                    "--temperature",
                    "0.5",
                    "--any-node",
                ],
            ),
        ),
    ));
    cases
}

fn all_cases(root: &TempDir) -> Vec<Case> {
    all_cases_with(root, build_command)
}

/// The 22 pinned cases, built by `build`: the launcher's `build_command`, or any other route to
/// the same adapters.
fn all_cases_with(root: &TempDir, build: Build) -> Vec<Case> {
    let mut cases = llama_cpp_cases(root, build);
    cases.extend(vllm_cases(root, build));
    cases.extend(ninfer_cases(root, build));
    cases.extend(freetoken_cases(root, build));
    cases.extend(strata_cases(root, build));
    cases.extend(polystrata_cases(root, build));
    cases
}

/// What one adapter assembles. `@root` stands for the temporary directory of the fixture and
/// `@strata-adapter` / `@polystrata-adapter` for the embedded Python launch adapters.
struct Expected {
    program: &'static str,
    args: &'static [&'static str],
    env: &'static [(&'static str, &'static str)],
    model_key: &'static str,
    port: u16,
    backend: BackendKind,
    backend_label: &'static str,
}

#[rustfmt::skip]
const EXPECTED: &[(&str, Expected)] = &[
        (
            "llama defaults",
            Expected {
                program: "/bin/true",
                args: &[
                    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600",
                    "-n", "32768", "-b", "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0",
                    "-t", "15", "-tb", "15", "--port", "8081",
                    "--slot-save-path", "@root/prompt-cache",
                ],
                env: &[],
                model_key: "llama-test",
                port: 8081,
                backend: BackendKind::LlamaCpp,
                backend_label: "llama-cpp",
            },
        ),
        (
            "llama preset with context, explicit port and request options",
            Expected {
                program: "/bin/true",
                args: &[
                    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "4096",
                    "-ctk", "q8_0", "-ctv", "q8_0", "-n", "32768", "-b", "1024", "-ub", "1024",
                    "--port", "18080", "--slot-save-path", "@root/prompt-cache",
                    "--reasoning", "off", "--temp", "0.3", "-t", "8", "-tb", "6",
                ],
                env: &[],
                model_key: "llama-test",
                port: 18080,
                backend: BackendKind::LlamaCpp,
                backend_label: "llama-cpp",
            },
        ),
        (
            "llama model owns its port and slot path",
            Expected {
                program: "/bin/true",
                args: &[
                    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600",
                    "-n", "32768", "-b", "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0",
                    "--port", "7777", "--slot-save-path", "/synthetic/slots", "-t", "15",
                    "-tb", "15",
                ],
                env: &[],
                model_key: "llama-test",
                port: 18080,
                backend: BackendKind::LlamaCpp,
                backend_label: "llama-cpp",
            },
        ),
        (
            "llama prompt cache off",
            Expected {
                program: "/bin/true",
                args: &[
                    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "65536",
                    "-ctk", "q8_0", "-ctv", "q8_0", "-n", "32768", "-b", "1024", "-ub", "1024",
                    "-t", "15", "-tb", "15", "--port", "8081", "--parallel", "2",
                ],
                env: &[],
                model_key: "llama-test",
                port: 8081,
                backend: BackendKind::LlamaCpp,
                backend_label: "llama-cpp",
            },
        ),
        (
            "llama vision and preset context",
            Expected {
                program: "/bin/true",
                args: &[
                    "-m", "@root/models/test.gguf", "--alias", "llama-test",
                    "--mmproj", "@root/models/vision/mmproj.gguf", "-c", "32768", "-ctk", "q8_0",
                    "-ctv", "q8_0", "-ngl", "99", "-t", "15", "-tb", "15",
                    "--slot-save-path", "@root/prompt-cache", "--port=9000",
                ],
                env: &[],
                model_key: "llama-test",
                port: 8081,
                backend: BackendKind::LlamaCpp,
                backend_label: "llama-cpp",
            },
        ),
        (
            "llama model environment",
            Expected {
                program: "/bin/true",
                args: &[
                    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600",
                    "-n", "32768", "-b", "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0",
                    "-t", "15", "-tb", "15", "--port", "8081",
                    "--slot-save-path", "@root/prompt-cache",
                ],
                env: &[("MODEL_NOTE_B", "second"), ("MODEL_NOTE_A", "first")],
                model_key: "llama-test",
                port: 8081,
                backend: BackendKind::LlamaCpp,
                backend_label: "llama-cpp",
            },
        ),
        (
            "vllm defaults",
            Expected {
                program: "/bin/true",
                args: &[
                    "serve", "example/model", "--host", "127.0.0.1", "--port", "8081",
                    "--served-model-name", "vllm-test", "--max-model-len", "4096",
                ],
                env: &[],
                model_key: "vllm-test",
                port: 8081,
                backend: BackendKind::Vllm,
                backend_label: "vllm",
            },
        ),
        (
            "vllm aliases, preset context, request options",
            Expected {
                program: "/bin/true",
                args: &[
                    "serve", "example/model", "--host", "127.0.0.1", "--port", "18084",
                    "--served-model-name", "vllm-a", "vllm-b", "--max-model-len", "8192",
                    "--dtype", "bfloat16", "--tensor-parallel-size", "2",
                ],
                env: &[],
                model_key: "vllm-test",
                port: 18084,
                backend: BackendKind::Vllm,
                backend_label: "vllm",
            },
        ),
        (
            "vllm model owns host, name and length",
            Expected {
                program: "/bin/true",
                args: &[
                    "serve", "example/model", "--host", "0.0.0.0", "--served-model-name", "custom",
                    "--max-model-len=2048", "--port", "9001",
                ],
                env: &[],
                model_key: "vllm-test",
                port: 8081,
                backend: BackendKind::Vllm,
                backend_label: "vllm",
            },
        ),
        (
            "vllm weights from the model directory",
            Expected {
                program: "/bin/true",
                args: &[
                    "serve", "@root/models/unused.gguf", "--host", "127.0.0.1", "--port", "18085",
                    "--served-model-name", "vllm-test", "--max-model-len", "4096",
                ],
                env: &[],
                model_key: "vllm-test",
                port: 18085,
                backend: BackendKind::Vllm,
                backend_label: "vllm",
            },
        ),
        (
            "vllm model environment",
            Expected {
                program: "/bin/true",
                args: &[
                    "serve", "example/model", "--host", "127.0.0.1", "--port", "8081",
                    "--served-model-name", "vllm-test", "--max-model-len", "4096",
                ],
                env: &[("MODEL_NOTE_B", "second"), ("MODEL_NOTE_A", "first")],
                model_key: "vllm-test",
                port: 8081,
                backend: BackendKind::Vllm,
                backend_label: "vllm",
            },
        ),
        (
            "ninfer defaults",
            Expected {
                program: "/bin/true",
                args: &[
                    "@root/models/test.ninfer", "--host", "127.0.0.1", "--port", "8081",
                    "--model-id", "ninfer-test", "--max-context", "4096", "--kv-capacity", "4096",
                ],
                env: &[],
                model_key: "ninfer-test",
                port: 8081,
                backend: BackendKind::NInfer,
                backend_label: "ninfer",
            },
        ),
        (
            "ninfer options at every level",
            Expected {
                program: "/bin/true",
                args: &[
                    "@root/models/test.ninfer", "--host", "127.0.0.1", "--port", "18086",
                    "--model-id", "served-id", "--max-context", "3072", "--kv-capacity", "auto",
                    "--profile", "fast", "--chunk", "4096", "--verbose",
                ],
                env: &[],
                model_key: "ninfer-test",
                port: 18086,
                backend: BackendKind::NInfer,
                backend_label: "ninfer",
            },
        ),
        (
            "ninfer explicit capacity",
            Expected {
                program: "/bin/true",
                args: &[
                    "@root/models/test.ninfer", "--host", "127.0.0.1", "--port", "8081",
                    "--model-id", "ninfer-test", "--max-context", "4096", "--kv-capacity", "9000",
                ],
                env: &[],
                model_key: "ninfer-test",
                port: 8081,
                backend: BackendKind::NInfer,
                backend_label: "ninfer",
            },
        ),
        (
            "ninfer model environment",
            Expected {
                program: "/bin/true",
                args: &[
                    "@root/models/test.ninfer", "--host", "127.0.0.1", "--port", "8081",
                    "--model-id", "ninfer-test", "--max-context", "4096", "--kv-capacity", "4096",
                ],
                env: &[("MODEL_NOTE_B", "second"), ("MODEL_NOTE_A", "first")],
                model_key: "ninfer-test",
                port: 8081,
                backend: BackendKind::NInfer,
                backend_label: "ninfer",
            },
        ),
        (
            "freetoken defaults",
            Expected {
                program: "/bin/true",
                args: &[
                    "-c", "from freetoken.cli import main; raise SystemExit(main())", "serve",
                    "--model", "@root/models/test.ftw", "--served-model-name", "freetoken-test",
                    "--host", "127.0.0.1", "--port", "8081", "--max-seq-len-override", "4096",
                    "--num-tokens", "4096",
                ],
                env: &[],
                model_key: "freetoken-test",
                port: 8081,
                backend: BackendKind::FreeToken,
                backend_label: "freetoken",
            },
        ),
        (
            "freetoken options at every level",
            Expected {
                program: "/bin/true",
                args: &[
                    "-c", "from freetoken.cli import main; raise SystemExit(main())", "serve",
                    "--model", "@root/models/test.ftw", "--served-model-name", "ft-served",
                    "--host", "127.0.0.1", "--port", "18087", "--max-seq-len-override", "4096",
                    "--num-tokens", "4096", "--seed", "1", "--max-batch=4", "--log-level", "debug",
                ],
                env: &[
                    ("FT_MODE", "fast"),
                ],
                model_key: "freetoken-test",
                port: 18087,
                backend: BackendKind::FreeToken,
                backend_label: "freetoken",
            },
        ),
        (
            "strata defaults",
            Expected {
                program: "/usr/bin/python3",
                args: &[
                    "-c", "@strata-adapter", "--runtime-dir", "@root/runtime",
                    "--server-script", "@root/runtime/serve/server.py",
                    "--engine-exe", "@root/runtime/engine/strata",
                    "--expert-profile", "@root/runtime/data/expert-profile.bin",
                    "--model", "@root/models/strata-fixture/model-00001-of-00002.gguf",
                    "--tokenizer", "@root/runtime/pack/tokenizer",
                    "--served-model-name", "inference-brain", "--host", "127.0.0.1",
                    "--port", "18082", "--max-context", "262144",
                    "--slot-save-path", "@root/prompt-cache",
                    "--expert-profile-save", "@root/prompt-cache/expert-profiles/llama-test-0fb40ef2bbf691bb.experts",
                    "--vision-exe", "@root/runtime/engine/strata-vision",
                    "--mmproj", "@root/models/strata-fixture/mmproj.gguf",
                    "--pack", "@root/runtime/pack", "--mtp", "@root/runtime/mtp",
                    "--expert-cache", "auto", "--prefill", "auto", "--spec", "4",
                    "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident", "32768", "--vision",
                    "--vram-reserve-mib", "700", "--image-max-tokens", "1024",
                    "--temperature", "1.0", "--top-p", "0.95", "--top-k", "20",
                    "--reasoning-effort", "xhigh", "--default-max-tokens", "100000",
                ],
                env: &[
                    ("STRATA_ATTN_DAILY", "0"),
                    ("STRATA_GR_DOWN_TG", "0"),
                    ("STRATA_GR_UP75", "0"),
                    ("STRATA_GU_SWIGLU", "0"),
                    ("STRATA_NO_PRESET", "1"),
                    ("STRATA_PF_FUSED", "0"),
                    ("STRATA_SIDE_MIXER", "0"),
                    ("STRATA_SM120_PERF", "0"),
                ],
                model_key: "llama-test",
                port: 18082,
                backend: BackendKind::Strata,
                backend_label: "llama-cpp",
            },
        ),
        (
            "strata coder profile, options at every level, cache off",
            Expected {
                program: "/usr/bin/python3",
                args: &[
                    "-c", "@strata-adapter", "--runtime-dir", "@root/runtime",
                    "--server-script", "@root/runtime/serve/server.py",
                    "--engine-exe", "@root/runtime/engine/strata",
                    "--expert-profile", "@root/runtime/data/expert-profile-coder.bin",
                    "--model", "@root/models/strata-fixture/model-00001-of-00002.gguf",
                    "--tokenizer", "@root/runtime/pack/tokenizer", "--expert-profile-kind", "coder",
                    "--served-model-name", "inference-brain", "--host", "127.0.0.1",
                    "--port", "8081", "--max-context", "262144",
                    "--vision-exe", "@root/runtime/engine/strata-vision",
                    "--mmproj", "@root/models/strata-fixture/mmproj.gguf",
                    "--pack", "@root/runtime/pack", "--mtp", "@root/runtime/mtp",
                    "--expert-cache", "auto", "--prefill", "auto", "--spec", "4",
                    "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident", "32768", "--vision",
                    "--vram-reserve-mib", "700", "--image-max-tokens", "1024",
                    "--temperature", "1.0", "--top-p", "0.95", "--top-k", "20",
                    "--reasoning-effort", "xhigh", "--default-max-tokens", "100000",
                    "--temperature", "0.5", "--spec=2", "--top-k", "32", "--prefill=auto",
                ],
                env: &[
                    ("STRATA_ATTN_DAILY", "0"),
                    ("STRATA_GR_DOWN_TG", "0"),
                    ("STRATA_GR_UP75", "0"),
                    ("STRATA_GU_SWIGLU", "0"),
                    ("STRATA_NO_PRESET", "1"),
                    ("STRATA_PF_FUSED", "0"),
                    ("STRATA_SIDE_MIXER", "1"),
                    ("STRATA_SM120_PERF", "0"),
                ],
                model_key: "llama-test",
                port: 8081,
                backend: BackendKind::Strata,
                backend_label: "llama-cpp",
            },
        ),
        (
            "strata without vision",
            Expected {
                program: "/usr/bin/python3",
                args: &[
                    "-c", "@strata-adapter", "--runtime-dir", "@root/runtime",
                    "--server-script", "@root/runtime/serve/server.py",
                    "--engine-exe", "@root/runtime/engine/strata",
                    "--expert-profile", "@root/runtime/data/expert-profile.bin",
                    "--model", "@root/models/strata-fixture/model-00001-of-00002.gguf",
                    "--tokenizer", "@root/runtime/pack/tokenizer",
                    "--served-model-name", "inference-brain", "--host", "127.0.0.1",
                    "--port", "18083", "--max-context", "262144",
                    "--slot-save-path", "@root/prompt-cache",
                    "--expert-profile-save", "@root/prompt-cache/expert-profiles/llama-test-0fb40ef2bbf691bb.experts",
                    "--pack", "@root/runtime/pack", "--mtp", "@root/runtime/mtp",
                    "--expert-cache", "auto", "--prefill", "auto", "--spec", "4",
                    "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident", "32768",
                    "--vram-reserve-mib", "700", "--temperature", "1.0", "--top-p", "0.95",
                    "--top-k", "20", "--reasoning-effort", "xhigh",
                    "--default-max-tokens", "100000", "--vram-reserve-mib", "512",
                ],
                env: &[
                    ("STRATA_ATTN_DAILY", "0"),
                    ("STRATA_GR_DOWN_TG", "0"),
                    ("STRATA_GR_UP75", "0"),
                    ("STRATA_GU_SWIGLU", "0"),
                    ("STRATA_NO_PRESET", "1"),
                    ("STRATA_PF_FUSED", "0"),
                    ("STRATA_SIDE_MIXER", "0"),
                    ("STRATA_SM120_PERF", "0"),
                ],
                model_key: "llama-test",
                port: 18083,
                backend: BackendKind::Strata,
                backend_label: "llama-cpp",
            },
        ),
        (
            "polystrata defaults",
            Expected {
                program: "/usr/bin/python3",
                args: &[
                    "-c", "@polystrata-adapter", "--runtime-dir", "@root/runtime",
                    "--server-script", "@root/runtime/serve/server.py",
                    "--engine-exe", "@polystrata-engine",
                    "--expert-profile", "@root/prompt-cache/expert-profiles/polystrata-test-1cbf49659e27a2c9.experts",
                    "--model", "@root/models/polystrata-test/weights/model-00001-of-00003.gguf",
                    "--served-model-name", "polystrata-test", "--host", "127.0.0.1",
                    "--port", "18083", "--max-context", "131072",
                    "--expert-profile-seed", "@root/runtime/data/expert-profile-test.txt",
                    "--tokenizer", "@root/models/polystrata-test/tokenizer", "--no-draft",
                ],
                env: &[
                    ("STRATA_NO_PRESET", "1"),
                ],
                model_key: "polystrata-test",
                port: 18083,
                backend: BackendKind::PolyStrata,
                backend_label: "polystrata",
            },
        ),
        (
            "polystrata options at every level",
            Expected {
                program: "/usr/bin/python3",
                args: &[
                    "-c", "@polystrata-adapter", "--runtime-dir", "@root/runtime",
                    "--server-script", "@root/runtime/serve/server.py",
                    "--engine-exe", "@polystrata-engine",
                    "--expert-profile", "@root/prompt-cache/expert-profiles/polystrata-test-1cbf49659e27a2c9.experts",
                    "--model", "@root/models/polystrata-test/weights/model-00001-of-00003.gguf",
                    "--served-model-name", "polystrata-test", "--host", "127.0.0.1",
                    "--port", "8081", "--max-context", "131072",
                    "--expert-profile-seed", "/synthetic/seed.txt",
                    "--tokenizer", "@root/models/polystrata-test/tokenizer", "--no-draft",
                    "--threads", "8", "--window=4", "--temperature", "0.5", "--any-node",
                ],
                env: &[
                    ("POLY_NOTE", "x"),
                    ("STRATA_NO_PRESET", "1"),
                ],
                model_key: "polystrata-test",
                port: 8081,
                backend: BackendKind::PolyStrata,
                backend_label: "polystrata",
            },
        ),
];

/// A path as the fixture spells it: `/` as the separator, whatever the platform joined it with.
/// Only Windows joins with `\`, so elsewhere the text is compared byte for byte.
fn slashed(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    }
}

/// `text` without a leading drive (`C:`), which Windows adds to a Unix-rooted path such as
/// `/synthetic/seed.txt` because that is not absolute there. Elsewhere it is returned as is.
fn without_drive(text: String) -> String {
    let drive = text.as_bytes();
    if cfg!(windows) && drive.len() > 2 && drive[0].is_ascii_alphabetic() && drive[1] == b':' {
        text[2..].to_owned()
    } else {
        text
    }
}

/// The argument at `index`, in the spelling the table uses: an argument that embeds the fixture
/// directory (`@root`) or is a Unix-rooted path is compared with `/` separators and without a
/// drive, so the pins hold where paths join with `\` and carry a drive.
fn portable(expected: &Expected, index: usize, text: String) -> String {
    match expected.args.get(index) {
        Some(arg) if arg.contains("@root") => slashed(&text),
        Some(arg) if arg.starts_with('/') => without_drive(slashed(&text)),
        _ => text,
    }
}

fn pinned_arg(root: &str, text: &str) -> String {
    let expanded = text.replace("@root", root);
    match text {
        "@root/runtime/engine/strata" | "@root/runtime/engine/strata-vision" => {
            format!("{expanded}{}", std::env::consts::EXE_SUFFIX)
        }
        _ => expanded,
    }
}

/// Checks `cases` (in the order of `all_cases_with`) against [`EXPECTED`], argument by argument
/// through [`portable`].
fn assert_pinned(root: &TempDir, cases: Vec<Case>) {
    let root_text = root.path().display().to_string();
    let expand = |text: &str| match text {
        "@strata-adapter" => include_str!("strata_adapter.py").to_string(),
        "@polystrata-adapter" => include_str!("polystrata_adapter.py").to_string(),
        "@polystrata-engine" => root
            .path()
            .join("runtime")
            .join(crate::backend_kind::strata_knobs::POLY_ENGINE_PATH)
            .display()
            .to_string(),
        other => pinned_arg(&root_text, other),
    };
    assert_eq!(
        cases.len(),
        EXPECTED.len(),
        "every case has its expectation"
    );
    for ((name, command), (expected_name, expected)) in cases.into_iter().zip(EXPECTED) {
        assert_eq!(name, *expected_name);
        let command = command.unwrap_or_else(|error| panic!("{name}: {error}"));
        let args: Vec<String> = expected
            .args
            .iter()
            .enumerate()
            .map(|(index, arg)| portable(expected, index, expand(arg)))
            .collect();
        let actual: Vec<String> = command
            .args
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, arg)| portable(expected, index, arg))
            .collect();
        let env: Vec<(String, String)> = expected
            .env
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        assert_eq!(actual, args, "{name}: arguments");
        assert_eq!(command.env, env, "{name}: environment");
        assert_eq!(
            command.program,
            std::path::Path::new(expected.program),
            "{name}: program"
        );
        assert_eq!(command.model_key, expected.model_key, "{name}: model key");
        assert_eq!(command.port, Port::from(expected.port), "{name}: port");
        assert_eq!(command.backend, expected.backend, "{name}: backend");
        assert_eq!(
            command.backend_label, expected.backend_label,
            "{name}: label"
        );
    }
}

#[test]
fn command_assembly_is_unchanged() {
    let root = TempDir::new("backends-assembly");
    assert_pinned(&root, all_cases(&root));
}
