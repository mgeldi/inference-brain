//! The preview as the core serves it: the catalog it reads is the one `app.toml` names (a relative
//! `config` below the working directory, as the daemon and the product service resolve it), a catalog
//! that is not there is the preview's own error and no file, and nothing is written either way. The
//! library of the preview itself is `preview_tests`; this file is only the core's wiring of it.
//! The machine is a fixture, so no card is probed — and the process whose device memory the preview
//! counts as coming free is the one the daemon's status names, which these tests pin.

use super::core_tests::attach;
use super::daemon_fixture_tests::{Answers, Harness, RecordingSink};
use super::error::DesktopError;
use super::preview::{KnobEdit, MachineMemory, PreviewError, Verdict};
use crate::testkit::gguf::Gguf;
use crate::testkit::toml_path;
use crate::units::Pid;
use std::fs;
use std::path::Path;

const MIB: usize = 1_048_576;

/// One llama.cpp row whose weights are a file of two MiB below `models/` of the run's directory.
/// `@MODELS@` and `@PROGRAM@` stand for two paths as TOML values (`testkit::toml_path`).
const CATALOG: &str = r#"schema = 2

[settings]
default_model = "plain"
default_preset = "balanced"
default_port = 18081
model_dir = @MODELS@
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = @PROGRAM@

[presets.balanced]
args = []

[[models]]
key = "plain"
file = "plain.gguf"
alias = "plain"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-t", "4", "-ngl", "99", "--jinja"]
"#;

/// A card of 4 GiB with 3 GiB free, and a host with plenty of RAM.
fn machine() -> MachineMemory {
    MachineMemory {
        gpu_total_mib: Some(4_096),
        gpu_free_mib: Some(3_000),
        gpu_held_by_model_mib: None,
        ram_total_mib: Some(60_000),
        ram_free_mib: Some(50_000),
    }
}

/// A run whose catalog is the one above and whose weights file is there.
fn run(label: &str) -> Harness {
    let harness = Harness::new(label);
    let text = CATALOG
        .replace("@MODELS@", &toml_path(&harness.dir.join("models")))
        .replace(
            "@PROGRAM@",
            &toml_path(&harness.dir.join("bin").join("llama-server")),
        );
    harness
        .dir
        .write("inference-brain.models.toml", text.as_bytes());
    harness.dir.write(
        "models/plain.gguf",
        Gguf::new().tail(vec![7u8; 2 * MIB]).bytes().as_slice(),
    );
    harness
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|read| {
            read.filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn the_core_previews_a_row_of_the_catalog_its_app_config_names_and_writes_nothing() {
    let harness = run("preview-core");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    let before = fs::read(harness.catalog_path()).expect("the catalog");
    let entries = names(harness.dir.path());

    let plain = core
        .profile_preview_on(machine(), "plain", &[])
        .expect("a row of the catalog previews");
    assert_eq!(plain.model, "plain");
    assert_eq!(plain.estimate.weights_mib, Some(2), "the file is two MiB");
    assert!(matches!(plain.verdict, Verdict::Fits { .. }), "{plain:?}");
    assert_eq!(
        plain.gpu.total_mib,
        Some(4_096),
        "the caller's machine is the card"
    );
    assert_eq!(plain.lift_required, None, "no edit, no lift");

    let edited = core
        .profile_preview_on(
            machine(),
            "plain",
            &[KnobEdit::new("context_per_slot", "65536")],
        )
        .expect("a staged edit previews");
    assert!(
        edited.estimate.kv_mib > plain.estimate.kv_mib,
        "a larger context is a larger cache: {:?} against {:?}",
        edited.estimate.kv_mib,
        plain.estimate.kv_mib
    );

    assert_eq!(
        fs::read(harness.catalog_path()).expect("the catalog"),
        before,
        "a preview does not touch the catalog"
    );
    assert_eq!(
        names(harness.dir.path()),
        entries,
        "and makes no file beside it"
    );
    core.force_quit();
}

#[test]
fn a_relative_config_is_previewed_below_the_working_directory() {
    let harness = run("preview-core-relative");
    fs::create_dir_all(harness.dir.join("models")).expect("a directory below the workdir");
    fs::rename(harness.catalog_path(), harness.dir.join("models/rel.toml"))
        .expect("move the catalog");
    harness.name_the_catalog("models/rel.toml");
    let (core, _fake, _sink) = attach(&harness, Answers::up());

    let preview = core.profile_preview_on(machine(), "plain", &[]).expect(
        "the file below the workdir is the one read, not one below this process's directory",
    );
    assert_eq!(preview.model, "plain");
    core.force_quit();
}

#[test]
fn a_missing_catalog_is_the_previews_error_and_no_file_is_made() {
    let harness = Harness::new("preview-core-missing");
    let nested = harness.dir.join("typo/dir/inference-brain.models.toml");
    harness.name_the_catalog(&nested.display().to_string());
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    let core = harness
        .start(harness.options(), &sink)
        .expect("a missing catalog is a state, not a failed start");

    match core.profile_preview_on(machine(), "plain", &[]) {
        Err(DesktopError::Preview(PreviewError::Catalog { path, .. })) => {
            assert_eq!(path, nested, "the error names the file app.toml names");
        }
        other => panic!("a preview without a catalog is the preview's own error: {other:?}"),
    }
    assert!(
        !nested.exists() && !nested.parent().is_some_and(Path::exists),
        "neither the catalog nor a directory for it is made"
    );
    core.force_quit();
}

#[test]
fn an_unknown_row_answers_with_the_previews_own_sentence() {
    let harness = run("preview-core-unknown");
    let (core, _fake, _sink) = attach(&harness, Answers::up());

    let error = core
        .profile_preview_on(machine(), "nope", &[])
        .expect_err("no such row");
    assert!(
        matches!(&error, DesktopError::Preview(PreviewError::UnknownModel { model }) if model == "nope"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "model nope is not in the catalog",
        "the window shows the preview's words, with no prefix of the core's"
    );
    core.force_quit();
}

/// The status of a daemon that runs a model: its process is the group leader the card's
/// `nvidia-smi` process list answers for.
const STATUS_WITH_MODEL: &str = r#"{"state":"running","model":"plain","pid":4242,"request_telemetry":{"gateway":{"in_flight":0}}}"#;
/// The status of a daemon with nothing on the card.
const STATUS_IDLE: &str = r#"{"state":"stopped","model":null,"pid":null,"request_telemetry":{"gateway":{"in_flight":0}}}"#;

#[test]
fn the_core_previews_against_the_process_the_daemon_says_is_running() {
    let harness = run("preview-core-held");
    let answers = Answers {
        status: STATUS_WITH_MODEL.to_owned(),
        ..Answers::up()
    };
    let (core, _fake, _sink) = attach(&harness, answers);

    assert_eq!(
        core.running_model_pid(),
        Some(Pid::from(4242)),
        "the device memory of the model the daemon runs is what a restart of any row frees"
    );
    core.force_quit();
}

#[test]
fn a_daemon_that_runs_no_model_gives_the_preview_nothing_to_count_as_free() {
    let harness = run("preview-core-idle");
    let answers = Answers {
        status: STATUS_IDLE.to_owned(),
        ..Answers::up()
    };
    let (core, fake, _sink) = attach(&harness, answers);

    assert_eq!(
        core.running_model_pid(),
        None,
        "a stopped daemon holds no card"
    );
    // A daemon that answers nothing is the same question answered the same way: the preview of a
    // row of the catalog works, and counts nothing as coming free.
    fake.go_offline();
    assert_eq!(
        core.running_model_pid(),
        None,
        "an unreachable daemon says nothing about a running model"
    );
    let preview = core
        .profile_preview_on(machine(), "plain", &[])
        .expect("the row of the catalog previews without a daemon");
    assert!(
        matches!(preview.verdict, Verdict::Fits { .. }),
        "the fixture machine, not a daemon read, is what it judged: {preview:?}"
    );
    core.force_quit();
}
