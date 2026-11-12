//! The version of an engine that is already on the PC (`product::engine_version`): one synthetic
//! folder per family with the files its adapter names, the order (files first, a program second),
//! a folder that states nothing, and the run of a program: asked once with `--version`, never while
//! a model serves, and never past its deadline. Names in the fixtures are synthetic.

use super::{Detected, MAX_RUN, Place, Run, RuntimeDirError, Source, detect, runtime_dir_of};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use crate::backends::builds::{ProbeCtx, ProbeHost, ProbeOutput};
use crate::backends::program::{ProgramSpec, VersionFile};
use crate::sync::LockExt;
use crate::testkit::TempDir;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

fn spec(kind: BackendKind) -> &'static ProgramSpec {
    adapter(kind).program()
}

/// What the files of the folder state for the engine whose program is `program` below `temp`.
fn from_files(kind: BackendKind, temp: &TempDir, program: &str) -> Detected {
    let program = temp.join(program);
    detect(
        spec(kind),
        &Place {
            program: &program,
            runtime_dir: None,
        },
        Run::Never,
    )
}

fn text_of(detected: &Detected) -> Option<&str> {
    detected
        .version
        .as_ref()
        .map(|version| version.text.as_str())
}

/// A Python environment at `<root>/<env>` with the program `<root>/<env>/bin/<name>`.
fn environment(temp: &TempDir, env: &str, program: &str) {
    temp.write(format!("{env}/pyvenv.cfg"), "home = /usr/bin\n");
    temp.write(format!("{env}/bin/{program}"), "");
}

fn dist_info(temp: &TempDir, env: &str, folder: &str, metadata: Option<&str>) {
    let base = format!("{env}/lib/python3.12/site-packages/{folder}");
    let (name, text) = metadata.map_or(("RECORD", ""), |text| ("METADATA", text));
    temp.write(format!("{base}/{name}"), text);
}

const HASH: &str = "3f1c2a9d8b7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a";

#[test]
fn strata_states_its_version_in_the_build_record() {
    let temp = TempDir::new("version-strata");
    environment(&temp, "checkout/.venv", "python");
    temp.write("checkout/engine/BUILD.json", r#"{"version": "0.1.44"}"#);

    let found = from_files(BackendKind::Strata, &temp, "checkout/.venv/bin/python");

    assert_eq!(text_of(&found), Some("0.1.44"));
    assert_eq!(
        found.version.map(|version| version.source),
        Some(Source::File(spec(BackendKind::Strata).files[0]))
    );
}

#[test]
fn strata_windows_control_bundle_requires_its_build_record() {
    let temp = TempDir::new("version-strata-windows");
    let python = temp.write("bundle/python/python.exe", "");
    let spec = spec(BackendKind::Strata);
    assert!(runtime_dir_of(spec, &python).is_err());

    temp.write("bundle/engine/BUILD.json", r#"{"version": "0.1.57"}"#);
    assert_eq!(runtime_dir_of(spec, &python).unwrap(), temp.join("bundle"));
    let found = from_files(BackendKind::Strata, &temp, "bundle/python/python.exe");
    assert_eq!(text_of(&found), Some("0.1.57"));
}

#[test]
fn polystrata_reads_the_build_record_of_the_server_it_ships() {
    let temp = TempDir::new("version-poly");
    environment(&temp, "checkout/.venv", "python");
    temp.write("checkout/engine/BUILD.json", r#"{"version": "0.1.55"}"#);

    let found = from_files(BackendKind::PolyStrata, &temp, "checkout/.venv/bin/python");

    assert_eq!(text_of(&found), Some("0.1.55"));
}

#[test]
fn a_build_record_that_is_no_version_states_none() {
    let temp = TempDir::new("version-record-bad");
    environment(&temp, "checkout/.venv", "python");
    for text in [
        r#"{"version": "has spaces"}"#,
        r#"{"version": 7}"#,
        r#"{"other": "1.0"}"#,
        "not json",
        "",
    ] {
        temp.write("checkout/engine/BUILD.json", text);
        let found = from_files(BackendKind::Strata, &temp, "checkout/.venv/bin/python");
        assert_eq!(found.version, None, "{text:?}");
    }
}

#[test]
fn llama_cpp_states_its_build_in_the_build_info_of_its_build_tree() {
    let temp = TempDir::new("version-llama");
    temp.write("llama/build/bin/llama-server", "");
    temp.write(
        "llama/build/common/build-info.cpp",
        "int LLAMA_BUILD_NUMBER = 11574;\nchar const *LLAMA_COMMIT = \"abc1234\";\n",
    );

    let found = from_files(BackendKind::LlamaCpp, &temp, "llama/build/bin/llama-server");

    assert_eq!(text_of(&found), Some("b11574"));
}

#[test]
fn a_llama_cpp_build_without_history_names_no_build() {
    let temp = TempDir::new("version-llama-zero");
    temp.write("llama/build/bin/llama-server", "");
    temp.write(
        "llama/build/common/build-info.cpp",
        "int LLAMA_BUILD_NUMBER = 0;\nchar const *LLAMA_COMMIT = \"unknown\";\n",
    );

    let found = from_files(BackendKind::LlamaCpp, &temp, "llama/build/bin/llama-server");

    assert_eq!(found.version, None);
}

#[test]
fn ninfer_states_its_version_in_the_project_call_of_its_source_tree() {
    let temp = TempDir::new("version-ninfer-cmake");
    temp.write("ninfer/build/bin/ninfer-serve", "");
    temp.write(
        "ninfer/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.20)\n# project(old VERSION 9.9.9)\nproject(ninfer\n  VERSION 0.3.1 # the release\n  LANGUAGES CXX CUDA)\n",
    );

    let found = from_files(BackendKind::NInfer, &temp, "ninfer/build/bin/ninfer-serve");

    assert_eq!(text_of(&found), Some("0.3.1"));
    assert_eq!(
        found.version.map(|version| version.source),
        Some(Source::File(VersionFile::CmakeProject))
    );
}

#[test]
fn a_project_call_without_a_version_states_none() {
    let temp = TempDir::new("version-ninfer-noversion");
    temp.write("ninfer/build/bin/ninfer-serve", "");
    temp.write(
        "ninfer/CMakeLists.txt",
        "project(ninfer LANGUAGES CXX)\nset(VERSION 1.2.3)\n",
    );

    let found = from_files(BackendKind::NInfer, &temp, "ninfer/build/bin/ninfer-serve");

    assert_eq!(found.version, None);
}

#[test]
fn a_git_checkout_states_its_short_commit_and_a_tag_that_names_it() {
    let temp = TempDir::new("version-git");
    temp.write("ninfer/build/bin/ninfer-serve", "");
    temp.write("ninfer/.git/HEAD", "ref: refs/heads/main\n");
    temp.write("ninfer/.git/refs/heads/main", format!("{HASH}\n"));

    let untagged = from_files(BackendKind::NInfer, &temp, "ninfer/build/bin/ninfer-serve");
    assert_eq!(text_of(&untagged), Some("3f1c2a9"));

    temp.write(
        "ninfer/.git/packed-refs",
        format!("# pack-refs\n{HASH} refs/tags/v0.2.0\n"),
    );
    let tagged = from_files(BackendKind::NInfer, &temp, "ninfer/build/bin/ninfer-serve");
    assert_eq!(text_of(&tagged), Some("v0.2.0"));
}

#[test]
fn an_annotated_tag_is_read_from_its_peeled_line() {
    let temp = TempDir::new("version-git-annotated");
    temp.write("ninfer/bin/ninfer-serve", "");
    temp.write("ninfer/.git/HEAD", format!("{HASH}\n"));
    temp.write(
        "ninfer/.git/packed-refs",
        format!(
            "{} refs/tags/v1.0.0\n^{HASH}\n{} refs/tags/v1.1.0\n^{}\n",
            "1".repeat(40),
            "2".repeat(40),
            "3".repeat(40),
        ),
    );

    let found = from_files(BackendKind::NInfer, &temp, "ninfer/bin/ninfer-serve");

    assert_eq!(text_of(&found), Some("v1.0.0"));
}

#[test]
fn a_worktree_checkout_is_read_through_its_gitdir_file() {
    let temp = TempDir::new("version-git-worktree");
    temp.write("ninfer/bin/ninfer-serve", "");
    temp.write("ninfer/.git", "gitdir: ../store/worktrees/one\n");
    temp.write("store/worktrees/one/HEAD", "ref: refs/heads/topic\n");
    temp.write("store/worktrees/one/commondir", "../..\n");
    temp.write("store/refs/heads/topic", format!("{HASH}\n"));

    let found = from_files(BackendKind::NInfer, &temp, "ninfer/bin/ninfer-serve");

    assert_eq!(text_of(&found), Some("3f1c2a9"));
}

#[test]
fn a_head_that_names_nothing_states_none() {
    let temp = TempDir::new("version-git-broken");
    temp.write("ninfer/bin/ninfer-serve", "");
    temp.write("ninfer/.git/HEAD", "ref: refs/heads/gone\n");

    let found = from_files(BackendKind::NInfer, &temp, "ninfer/bin/ninfer-serve");

    assert_eq!(found.version, None);
}

#[test]
fn vllm_states_its_version_in_the_metadata_of_its_environment() {
    let temp = TempDir::new("version-vllm");
    environment(&temp, "serve/.venv", "vllm");
    dist_info(
        &temp,
        "serve/.venv",
        "vllm-0.11.0+cu121.dist-info",
        Some("Metadata-Version: 2.1\nName: vllm\nVersion: 0.11.0+cu121\n"),
    );
    // A package of another name is not the engine.
    dist_info(
        &temp,
        "serve/.venv",
        "vllm_flash-9.9.9.dist-info",
        Some("Name: vllm_flash\nVersion: 9.9.9\n"),
    );

    let found = from_files(BackendKind::Vllm, &temp, "serve/.venv/bin/vllm");

    assert_eq!(text_of(&found), Some("0.11.0"), "the local part is dropped");
}

#[test]
fn freetoken_states_its_version_in_the_metadata_or_the_name_of_its_package() {
    let temp = TempDir::new("version-freetoken");
    environment(&temp, "ft/.venv", "python");
    dist_info(&temp, "ft/.venv", "FreeToken-0.4.2.dist-info", None);

    let by_name = from_files(BackendKind::FreeToken, &temp, "ft/.venv/bin/python");
    assert_eq!(text_of(&by_name), Some("0.4.2"));

    dist_info(
        &temp,
        "ft/.venv",
        "FreeToken-0.4.2.dist-info",
        Some("Name: FreeToken\nVersion: 0.4.3\n"),
    );
    let by_metadata = from_files(BackendKind::FreeToken, &temp, "ft/.venv/bin/python");
    assert_eq!(text_of(&by_metadata), Some("0.4.3"));
}

#[test]
fn a_folder_that_states_nothing_states_no_version_for_any_engine() {
    let temp = TempDir::new("version-nothing");
    for kind in BackendKind::ALL {
        let name = adapter(kind).program().names[0];
        environment(&temp, "empty/.venv", name);
        let found = from_files(kind, &temp, &format!("empty/.venv/bin/{name}"));
        assert_eq!(found.version, None, "{}", kind.as_str());
        assert!(found.held.is_none());
    }
}

/// A llama.cpp install below `temp`: `llama/build/bin/llama-server`, which may be run.
fn llama_program(temp: &TempDir) -> PathBuf {
    let program = temp.write("llama/build/bin/llama-server", "synthetic program");
    make_executable(&program);
    program
}

fn place(program: &Path) -> Place<'_> {
    Place {
        program,
        runtime_dir: None,
    }
}

fn may_run<'a>(host: &'a Host, ctx: &'a ProbeCtx, deadline: Duration) -> Run<'a> {
    Run::When {
        host,
        ctx,
        deadline,
    }
}

#[test]
fn the_files_come_before_the_program() {
    let temp = TempDir::new("version-order");
    let program = llama_program(&temp);
    temp.write(
        "llama/build/common/build-info.cpp",
        "int LLAMA_BUILD_NUMBER = 11574;\n",
    );
    let host = Host::printing("version: 9999 (abc123)\n");
    let ctx = ProbeCtx::new(|| false);

    let found = detect(
        spec(BackendKind::LlamaCpp),
        &place(&program),
        may_run(&host, &ctx, MAX_RUN),
    );

    assert_eq!(text_of(&found), Some("b11574"));
    assert!(host.ran().is_empty(), "a version in the files runs nothing");
}

#[test]
fn llama_cpp_is_asked_for_its_build_only_when_no_file_states_it_and_the_caller_allows_it() {
    let temp = TempDir::new("version-ask");
    let program = llama_program(&temp);
    let host = Host::printing("ggml_cuda_init: found 1 CUDA devices\nversion: 11574 (abc123)\n");
    let ctx = ProbeCtx::new(|| false);

    let never = detect(spec(BackendKind::LlamaCpp), &place(&program), Run::Never);
    assert_eq!(never.version, None);
    assert!(host.ran().is_empty());

    let asked = detect(
        spec(BackendKind::LlamaCpp),
        &place(&program),
        may_run(&host, &ctx, MAX_RUN),
    );
    assert_eq!(text_of(&asked), Some("b11574"));
    assert_eq!(
        asked.version.map(|version| version.source),
        Some(Source::Program)
    );
    assert_eq!(
        host.ran(),
        [(program, vec!["--version".to_owned()])],
        "the program is run once, with the flag and nothing else"
    );
}

#[test]
fn no_other_engine_is_ever_run_to_ask_for_its_version() {
    // NInfer reads any first argument but `--help` as the model to serve (it binds its port and
    // starts the CUDA runtime for it) and vLLM imports its GPU libraries: neither is started for a
    // version, with no file, with a caller that allows it and with no model serving.
    let temp = TempDir::new("version-never-run");
    let ctx = ProbeCtx::new(|| false);
    for (kind, name) in [
        (BackendKind::NInfer, "ninfer/bin/ninfer-serve"),
        (BackendKind::Vllm, "vllm-env/bin/vllm"),
        (BackendKind::Strata, "strata/.venv/bin/python"),
        (BackendKind::PolyStrata, "poly/.venv/bin/python"),
    ] {
        let program = temp.write(name, "synthetic program");
        make_executable(&program);
        let host = Host::printing("tool 0.3.1\nversion: 11574 (abc123)\n");

        let found = detect(spec(kind), &place(&program), may_run(&host, &ctx, MAX_RUN));

        assert_eq!(found.version, None, "{}", kind.as_str());
        assert!(found.held.is_none(), "{}", kind.as_str());
        assert!(host.ran().is_empty(), "{} was started", kind.as_str());
    }
}

#[test]
fn a_program_that_prints_no_version_or_fails_states_none() {
    let temp = TempDir::new("version-ask-none");
    let program = llama_program(&temp);
    let ctx = ProbeCtx::new(|| false);
    for host in [
        Host::printing("usage: llama-server [options]\n"),
        Host::printing("version: 0 (unknown)\n"),
        Host::failing("version: 11574 (abc123)\n"),
    ] {
        let found = detect(
            spec(BackendKind::LlamaCpp),
            &place(&program),
            may_run(&host, &ctx, MAX_RUN),
        );
        assert_eq!(found.version, None);
        assert!(found.held.is_none());
    }
}

#[test]
fn a_model_that_serves_holds_the_program_back_but_not_the_files() {
    let temp = TempDir::new("version-held");
    let program = llama_program(&temp);
    let host = Host::printing("version: 11574 (abc123)\n");
    let ctx = ProbeCtx::new(|| true);

    let held = detect(
        spec(BackendKind::LlamaCpp),
        &place(&program),
        may_run(&host, &ctx, MAX_RUN),
    );
    assert_eq!(held.version, None);
    assert!(held.held.is_some());
    assert!(host.ran().is_empty());

    temp.write(
        "llama/build/common/build-info.cpp",
        "int LLAMA_BUILD_NUMBER = 6871;\n",
    );
    let files = detect(
        spec(BackendKind::LlamaCpp),
        &place(&program),
        may_run(&host, &ctx, MAX_RUN),
    );
    assert_eq!(text_of(&files), Some("b6871"));
    assert!(files.held.is_none(), "nothing needed to be run");
}

#[test]
fn a_run_never_lasts_longer_than_five_seconds() {
    assert!(MAX_RUN <= Duration::from_secs(5));
    let temp = TempDir::new("version-cap");
    let program = llama_program(&temp);
    let host = Host::printing("version: 11574 (abc123)\n");

    let _ = detect(
        spec(BackendKind::LlamaCpp),
        &place(&program),
        may_run(&host, &ProbeCtx::new(|| false), Duration::from_secs(600)),
    );

    assert_eq!(host.deadlines(), [MAX_RUN]);
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .expect("make the fake program executable");
    }
    #[cfg(not(unix))]
    let _ = path; // best effort: a file counts as runnable by its extension on this platform
}

/// A host that prints `text` for every probe and remembers what was run and for how long it was
/// allowed to.
struct Host {
    text: &'static str,
    success: bool,
    ran: Mutex<Vec<(PathBuf, Vec<String>, Duration)>>,
}

impl Host {
    fn printing(text: &'static str) -> Self {
        Self {
            text,
            success: true,
            ran: Mutex::new(Vec::new()),
        }
    }

    fn failing(text: &'static str) -> Self {
        Self {
            success: false,
            ..Self::printing(text)
        }
    }

    fn ran(&self) -> Vec<(PathBuf, Vec<String>)> {
        self.ran
            .lock_recover()
            .iter()
            .map(|(program, args, _)| (program.clone(), args.clone()))
            .collect()
    }

    fn deadlines(&self) -> Vec<Duration> {
        self.ran
            .lock_recover()
            .iter()
            .map(|(_, _, deadline)| *deadline)
            .collect()
    }
}

impl ProbeHost for Host {
    fn run(&self, program: &Path, args: &[&str], deadline: Duration) -> io::Result<ProbeOutput> {
        self.ran.lock_recover().push((
            program.to_path_buf(),
            args.iter().map(|arg| (*arg).to_owned()).collect(),
            deadline,
        ));
        Ok(ProbeOutput {
            success: self.success,
            text: self.text.to_owned(),
        })
    }
}

#[test]
fn a_system_interpreter_states_no_version() {
    let temp = TempDir::new("version-system");
    // Nothing beside it: no environment marker, and no build record in the folder above `usr`.
    temp.write("usr/local/bin/python", "");

    let found = from_files(BackendKind::Strata, &temp, "usr/local/bin/python");

    assert_eq!(
        found.version, None,
        "no environment holds the interpreter, and no checkout above it, so no version"
    );
}

#[test]
fn a_venv_layout_registers_the_folder_that_holds_the_environment() {
    let temp = TempDir::new("holder-venv");
    environment(&temp, "checkout/.venv", "python");
    temp.write("checkout/engine/BUILD.json", r#"{"version": "0.1.44"}"#);

    let derived = runtime_dir_of(
        spec(BackendKind::Strata),
        &temp.join("checkout/.venv/bin/python"),
    )
    .expect("the checkout and its build record are there");

    assert_eq!(
        derived,
        temp.join("checkout"),
        "the checkout holds the environment; the derivation is the holder"
    );
}

#[test]
fn a_bare_venv_registers_the_venv_itself() {
    let temp = TempDir::new("bare-venv");
    environment(&temp, "env", "python");

    let derived = runtime_dir_of(spec(BackendKind::FreeToken), &temp.join("env/bin/python"))
        .expect("the environment is there");

    assert_eq!(
        derived,
        temp.join("env"),
        "the venv is the installation folder of this engine, and nothing above it"
    );
}

#[test]
fn a_system_interpreter_is_refused_with_the_error_that_names_it() {
    let temp = TempDir::new("refused-system");
    temp.write("usr/bin/python", "");

    let error = runtime_dir_of(spec(BackendKind::Strata), &temp.join("usr/bin/python"))
        .expect_err("no environment holds this interpreter");

    assert!(matches!(error, RuntimeDirError::NoEnvironment { .. }));
    assert!(
        error.to_string().contains("usr/bin/python"),
        "the words name the picked file: {error}"
    );
}

#[test]
fn an_environment_at_the_top_has_no_holder_of_its_own() {
    let error = runtime_dir_of(spec(BackendKind::Strata), Path::new("/.venv/bin/python"))
        .expect_err("the top holds no checkout");
    assert!(matches!(error, RuntimeDirError::AtTop { .. }));

    // A system interpreter: the folder three levels up is the top itself.
    let error = runtime_dir_of(spec(BackendKind::Strata), Path::new("/usr/bin/python3"))
        .expect_err("the top holds no checkout");
    assert!(matches!(error, RuntimeDirError::AtTop { .. }));

    if let Some(home) = std::env::var_os("HOME") {
        for relative in [".venv/bin/python", ".local/bin/python3"] {
            let program = Path::new(&home).join(relative);
            let error = runtime_dir_of(spec(BackendKind::Strata), &program)
                .expect_err("the home holds none");
            assert!(matches!(error, RuntimeDirError::AtTop { .. }), "{relative}");
        }
    }
}

#[test]
fn a_venv_checkout_with_no_build_record_registers_the_checkout() {
    // The checkout of Strata or PolyStrata that was not built here: an environment is there, and
    // the folder above it holds no `engine/BUILD.json`. It was accepted before, and is now.
    for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
        let temp = TempDir::new("holder-no-record");
        environment(&temp, "checkout/.venv", "python");

        let derived = runtime_dir_of(spec(kind), &temp.join("checkout/.venv/bin/python"))
            .expect("the environment is there");

        assert_eq!(derived, temp.join("checkout"), "{}", kind.as_str());
        let found = from_files(kind, &temp, "checkout/.venv/bin/python");
        assert_eq!(
            found.version,
            None,
            "{}: no record, no repository",
            kind.as_str()
        );
    }
}

#[test]
fn a_conda_checkout_with_no_build_record_registers_the_checkout() {
    let temp = TempDir::new("holder-conda-no-record");
    std::fs::create_dir_all(temp.join("checkout/env/conda-meta")).expect("the conda-meta folder");
    temp.write("checkout/env/bin/python", "");

    let derived = runtime_dir_of(
        spec(BackendKind::Strata),
        &temp.join("checkout/env/bin/python"),
    )
    .expect("a conda environment is an environment");

    assert_eq!(derived, temp.join("checkout"));
}

#[test]
fn a_venv_with_a_folder_of_its_own_above_it_registers_that_folder_as_before() {
    let temp = TempDir::new("bare-venv-strata");
    environment(&temp, "strata-env", "python");

    let derived = runtime_dir_of(
        spec(BackendKind::Strata),
        &temp.join("strata-env/bin/python"),
    )
    .expect("an environment that is there, under a folder that is not the top");

    assert_eq!(
        derived,
        temp.path(),
        "the folder above the environment, as every earlier release registered it"
    );
}

#[test]
fn a_conda_environment_is_an_environment_of_its_own() {
    let temp = TempDir::new("version-conda");
    // A conda environment marks itself with a `conda-meta` folder, not a `pyvenv.cfg`.
    std::fs::create_dir_all(temp.join("conda/envs/vllm/conda-meta"))
        .expect("the conda-meta folder");
    temp.write("conda/envs/vllm/bin/vllm", "");

    let derived = runtime_dir_of(
        spec(BackendKind::Vllm),
        &temp.join("conda/envs/vllm/bin/vllm"),
    )
    .expect("the conda environment is there");

    assert_eq!(
        derived,
        temp.join("conda/envs/vllm"),
        "the conda environment is the installation folder, and nothing above it"
    );
}

#[test]
fn a_console_script_outside_an_environment_registers_its_own_folder() {
    let temp = TempDir::new("version-console");
    temp.write("usr/bin/vllm", "");

    let derived =
        runtime_dir_of(spec(BackendKind::Vllm), &temp.join("usr/bin/vllm")).expect("a program");

    assert_eq!(
        derived,
        temp.join("usr/bin"),
        "the folder the script sits in, never the top and never above an environment"
    );
}

#[test]
fn a_managed_bundle_registers_the_root_that_holds_its_build_record() {
    let temp = TempDir::new("version-bundle");
    // The Control bundle layout: the interpreter is `python/bin/python3`, the build record is
    // `engine/BUILD.json` at the root, and there is no `pyvenv.cfg` anywhere.
    temp.write("python/bin/python3", "");
    temp.write("engine/BUILD.json", r#"{"version": "0.1.55"}"#);

    let found = from_files(BackendKind::Strata, &temp, "python/bin/python3");

    assert_eq!(
        text_of(&found),
        Some("0.1.55"),
        "the build record of the bundle states the version"
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_interpreter_keeps_the_folder_of_the_link_not_of_the_target() {
    use std::os::unix::fs::symlink;

    let system = TempDir::new("holder-symlink-system");
    let interpreter = system.join("python3");
    std::fs::write(&interpreter, "#!/bin/sh\nexit 0\n").expect("an interpreter");
    let temp = TempDir::new("holder-symlink");
    environment(&temp, "checkout/.venv", "python");
    temp.write("checkout/engine/BUILD.json", r#"{"version": "0.1.44"}"#);
    std::fs::remove_file(temp.join("checkout/.venv/bin/python")).expect("room for the link");
    symlink(&interpreter, temp.join("checkout/.venv/bin/python")).expect("link the interpreter");

    let derived = runtime_dir_of(
        spec(BackendKind::Strata),
        &temp.join("checkout/.venv/bin/python"),
    )
    .expect("the link is in the environment");

    assert_eq!(
        derived,
        temp.join("checkout"),
        "the derivation follows the link the person picked, not its target"
    );
}

#[cfg(unix)]
mod real_program {
    use super::*;
    use crate::backends::builds::SystemProbeHost;
    use crate::testkit::backend::write_fake_server;

    fn ask(temp: &TempDir, deadline: Duration) -> Detected {
        let program = temp.join("llama/build/bin/llama-server");
        detect(
            spec(BackendKind::LlamaCpp),
            &place(&program),
            Run::When {
                host: &SystemProbeHost,
                ctx: &ProbeCtx::new(|| false),
                deadline,
            },
        )
    }

    #[test]
    fn a_bash_program_is_run_with_the_flag_and_its_output_is_read() {
        let temp = TempDir::new("version-real");
        write_fake_server(
            &temp.join("llama/build/bin/llama-server"),
            "#!/usr/bin/env bash\nif [ \"$1\" = \"--version\" ] && [ \"$#\" -eq 1 ]; then\n  echo 'version: 7001 (synthetic)'\nelse\n  echo 'unexpected arguments' >&2\n  exit 2\nfi\n",
        );

        let found = ask(&temp, MAX_RUN);

        assert_eq!(text_of(&found), Some("b7001"));
    }

    #[test]
    fn a_program_that_does_not_answer_in_time_is_given_up() {
        let temp = TempDir::new("version-timeout");
        // Were the run waited for, the answer below would be read: the version proves it was not.
        write_fake_server(
            &temp.join("llama/build/bin/llama-server"),
            "#!/usr/bin/env bash\nsleep 30\necho 'version: 9999 (synthetic)'\n",
        );

        let found = ask(&temp, Duration::from_millis(300));

        assert_eq!(found.version, None);
        assert!(found.held.is_none());
    }

    #[test]
    fn what_a_program_prints_is_capped() {
        let temp = TempDir::new("version-flood");
        // The version comes after more than the cap of output.
        write_fake_server(
            &temp.join("llama/build/bin/llama-server"),
            "#!/usr/bin/env bash\nhead -c 3000000 /dev/zero | tr '\\0' 'x'\necho\necho 'version: 9999 (synthetic)'\n",
        );

        let found = ask(&temp, MAX_RUN);

        assert_eq!(
            found.version, None,
            "the version past the cap is never seen"
        );
    }
}

/// WIN-130: the portable Windows layout the product installs FreeToken in, as it lies on the test
/// PC: `python\python.exe` with the package in `python\Lib\site-packages` (WIN-134 read one folder
/// too high, so "Take over existing" found the program and no version).
#[test]
fn freetoken_of_the_portable_windows_layout_states_its_version() {
    let temp = TempDir::new("version-freetoken-windows");
    temp.write("freetoken/0.2.2/python/python.exe", "");
    temp.write(
        "freetoken/0.2.2/python/Lib/site-packages/freetoken-0.2.2+g9866a699f.dist-info/METADATA",
        "Metadata-Version: 2.1\nName: freetoken\nVersion: 0.2.2+g9866a699f\n",
    );

    let found = from_files(
        BackendKind::FreeToken,
        &temp,
        "freetoken/0.2.2/python/python.exe",
    );

    assert_eq!(text_of(&found), Some("0.2.2"));
}
