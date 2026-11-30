//! WIN-55 end to end: `validate_launch` refuses a FreeToken start whose model needs a kernel the
//! pinned runtime's cache lacks when the build cannot run, and lets it go on once the tools are
//! there. The cache rule is established for the Windows layout only, so this runs on Windows.
//!
//! The row's environment names every place a tool or a cache override could come from, so the
//! machine's own CUDA, Visual Studio or variables decide nothing.
use crate::config::{Config, parse_config};
use crate::launch::LaunchCommand;
use crate::launcher::validate_launch;
use crate::testkit::TempDir;
use crate::units::Port;
use std::path::Path;

const PIN: &str = "freetoken-0.2.3+g5d1655d72.dist-info";
const CACHE: &str = "freetoken_kernel_cache/jit_cache";
const STORE: &str = "freetoken__store_2048_128_1_false";
const INDEX: &str = "freetoken__index_2048_4_128_1_false";

fn catalog() -> Config {
    parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap()
}

/// A portable FreeToken runtime holding `cached` kernels and a Qwen3 0.6B-shaped model.
fn runtime(root: &Path, cached: &[&str]) -> (std::path::PathBuf, std::path::PathBuf) {
    let python = root.join("runtime/python");
    let packages = python.join("Lib/site-packages");
    std::fs::create_dir_all(packages.join(PIN)).unwrap();
    std::fs::create_dir_all(packages.join(CACHE)).unwrap();
    for name in cached {
        std::fs::create_dir(packages.join(CACHE).join(name)).unwrap();
    }
    std::fs::write(python.join("python.exe"), b"synthetic").unwrap();
    let model = root.join("model");
    std::fs::create_dir(&model).unwrap();
    std::fs::write(
        model.join("config.json"),
        r#"{"architectures":["Qwen3ForCausalLM"],"torch_dtype":"bfloat16","hidden_size":1024,
        "num_key_value_heads":8,"head_dim":128}"#,
    )
    .unwrap();
    (python.join("python.exe"), model)
}

/// The start of the fixture's FreeToken row; `path` is the only folder a tool may be found in.
fn command(program: &Path, model: &Path, nowhere: &Path, path: &Path) -> LaunchCommand {
    let nowhere = nowhere.display().to_string();
    let mut env: Vec<(String, String)> = [
        "CUDA_HOME",
        "CUDA_PATH",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ]
    .iter()
    .map(|name| ((*name).to_owned(), nowhere.clone()))
    .collect();
    for name in [
        "CXX",
        "CC",
        "FREETOKEN_KERNEL_CACHE_DIR",
        "FREETOKEN_DISABLE_KERNEL_CACHE",
        "FREETOKEN_DISABLE_JIT",
    ] {
        env.push((name.to_owned(), String::new()));
    }
    env.push(("PATH".to_owned(), path.display().to_string()));
    LaunchCommand {
        program: program.to_path_buf(),
        args: vec!["--model".to_owned(), model.display().to_string()],
        env,
        model_key: "freetoken-test".to_owned(),
        port: Port::from(8081),
        backend: crate::backend_kind::BackendKind::FreeToken,
        backend_label: String::new(),
    }
}

fn toolchain(root: &Path) -> std::path::PathBuf {
    let bin = root.join("tools/bin");
    std::fs::create_dir_all(&bin).unwrap();
    for program in ["nvcc", "cl", "ninja"] {
        std::fs::write(bin.join(format!("{program}.exe")), b"").unwrap();
    }
    bin
}

#[test]
fn a_start_needing_an_uncached_kernel_without_the_tools_is_refused_before_anything_runs() {
    let temp = TempDir::new("kernel-jit-validate");
    let (program, model) = runtime(temp.path(), &[STORE]);
    let nowhere = temp.join("nowhere");
    std::fs::create_dir(&nowhere).unwrap();
    let start = command(&program, &model, &nowhere, &nowhere);

    let error = validate_launch(&catalog(), &start).unwrap_err();

    assert_eq!(error.code(), "kernels_not_cached", "{error}");
    assert!(error.to_string().contains(INDEX), "{error}");
}

#[test]
fn the_row_turning_the_build_off_is_refused_with_its_own_code_whatever_the_tools() {
    let temp = TempDir::new("kernel-jit-validate");
    let (program, model) = runtime(temp.path(), &[STORE]);
    let nowhere = temp.join("nowhere");
    std::fs::create_dir(&nowhere).unwrap();
    let mut start = command(&program, &model, &nowhere, &toolchain(temp.path()));
    start
        .env
        .push(("FREETOKEN_DISABLE_JIT".to_owned(), "1".to_owned()));

    let error = validate_launch(&catalog(), &start).unwrap_err();

    assert_eq!(error.code(), "kernels_jit_off", "{error}");
}

#[test]
fn the_tools_on_the_rows_path_or_a_cached_kernel_let_the_start_go_on() {
    let temp = TempDir::new("kernel-jit-validate");
    let (program, model) = runtime(temp.path(), &[STORE]);
    let nowhere = temp.join("nowhere");
    std::fs::create_dir(&nowhere).unwrap();
    let tools = toolchain(temp.path());
    validate_launch(&catalog(), &command(&program, &model, &nowhere, &tools)).unwrap();

    let covered = TempDir::new("kernel-jit-validate");
    let (program, model) = runtime(covered.path(), &[STORE, INDEX]);
    validate_launch(&catalog(), &command(&program, &model, &nowhere, &nowhere)).unwrap();
}
