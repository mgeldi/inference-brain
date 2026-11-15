//! A Strata launch whose row names an `--mtp` folder that is not complete runs without its draft
//! layers and says so once, as a `draft_layers_unavailable` warning of the event log
//! (`backends::strata_mtp`): one for each launch that is installed, none for a complete folder or
//! a row without `--mtp`. The program is a script that waits.

use super::*;
use crate::backends::strata::install_test_runtime;
use crate::testkit::backend::isolate_cache_dirs;
use serde_json::Value;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");

/// The catalog's one model as a Strata row on a runtime whose MTP folder is complete.
fn strata(temp: &TempDir) -> Config {
    let mut config = parse_config(CATALOG).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    let program = temp.join("fake-strata");
    write_fake_server(&program, "#!/usr/bin/env bash\nexec sleep 60\n");
    config.backends.get_mut("llama-cpp").unwrap().program = program;
    install_test_runtime(&mut config, "llama-test", &temp.join("runtime"));
    config
}

/// A supervisor on `config` with a card that has room for the row.
fn supervisor(config: Config) -> Supervisor {
    let supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    supervisor
}

/// Starts the row once more: a switch to the model that runs restarts it.
fn launch(supervisor: &mut Supervisor) {
    let request = LaunchRequest {
        model: "llama-test".to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(unused_loopback_port())),
        extra_args: Vec::new(),
    };
    supervisor.switch(request, EventKind::Started).unwrap();
}

/// The `draft_layers_unavailable` events so far, as `(severity, model, message)`.
fn warnings(supervisor: &Supervisor) -> Vec<(String, String, String)> {
    let events: Value = serde_json::from_str(&supervisor.events_json()).unwrap();
    let text = |value: &Value| value.as_str().unwrap_or("-").to_owned();
    events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "draft_layers_unavailable")
        .map(|event| {
            (
                text(&event["severity"]),
                text(&event["model"]),
                text(&event["message"]),
            )
        })
        .collect()
}

/// The warnings of one launch of `config`.
fn launched(config: Config) -> Vec<(String, String, String)> {
    let mut supervisor = supervisor(config);
    launch(&mut supervisor);
    let events = warnings(&supervisor);
    supervisor.shutdown();
    events
}

fn sentence(folder: &Path, problem: &str) -> String {
    format!(
        "model llama-test: the --mtp folder {} {problem}, so the model starts without its draft \
         layers and runs slower",
        folder.display()
    )
}

#[test]
fn an_incomplete_folder_is_one_warning_naming_the_model_the_folder_and_the_file() {
    let temp = TempDir::new("supervisor");
    let config = strata(&temp);
    let folder = temp.join("runtime/mtp");
    fs::remove_file(folder.join("experts.bin")).unwrap();
    let events = launched(config);
    assert_eq!(events.len(), 1, "{events:?}");
    let (severity, model, message) = &events[0];
    assert_eq!((severity.as_str(), model.as_str()), ("warn", "llama-test"));
    assert_eq!(message, &sentence(&folder, "has no experts.bin"));
}

/// A model that sleeps and wakes starts many times on the same folder: the log says it once. A
/// different problem of the folder is a new warning.
#[test]
fn a_folder_is_warned_of_once_per_run_and_again_when_its_problem_changes() {
    let temp = TempDir::new("supervisor");
    let config = strata(&temp);
    let folder = temp.join("runtime/mtp");
    fs::remove_file(folder.join("experts.bin")).unwrap();
    let mut supervisor = supervisor(config);
    for _ in 0..3 {
        launch(&mut supervisor);
    }
    assert_eq!(
        warnings(&supervisor).len(),
        1,
        "{:?}",
        warnings(&supervisor)
    );
    fs::remove_file(folder.join("dense.bin")).unwrap();
    launch(&mut supervisor);
    launch(&mut supervisor);
    let events = warnings(&supervisor);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[1].2, sentence(&folder, "has no dense.bin"));
    supervisor.shutdown();
}

#[test]
fn a_complete_folder_and_a_row_without_mtp_say_nothing() {
    let temp = TempDir::new("supervisor");
    assert_eq!(launched(strata(&temp)), Vec::new());
    let other = TempDir::new("supervisor");
    let mut config = strata(&other);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "llama-test")
        .unwrap();
    let at = model.args.iter().position(|arg| arg == "--mtp").unwrap();
    model.args.drain(at..at + 2);
    assert_eq!(launched(config), Vec::new());
}

/// `--mtp=<folder>` is the same option as `--mtp <folder>`: the line keeps it, and the status says
/// the model runs with draft layers.
#[test]
fn the_status_reads_the_inline_spelling_of_a_kept_folder() {
    let temp = TempDir::new("supervisor");
    let mut config = strata(&temp);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "llama-test")
        .unwrap();
    let at = model.args.iter().position(|arg| arg == "--mtp").unwrap();
    let inline = format!("--mtp={}", model.args[at + 1]);
    model.args.splice(at..at + 2, [inline]);
    let mut supervisor = supervisor(config);
    launch(&mut supervisor);
    assert_eq!(supervisor.status_value()["draft_layers"], true);
    assert!(warnings(&supervisor).is_empty());
    supervisor.shutdown();
}
