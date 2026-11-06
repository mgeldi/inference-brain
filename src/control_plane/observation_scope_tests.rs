//! The scope of the board's mapping reading (Task AA4): which files the observer asks the kernel
//! about, as the plane builds it from the row of the model that runs.
//!
//! `ControlPlane::model_files` is the one place that turns a row's artifact into a
//! `platform::machine::ModelFiles`; the reading itself is `platform::machine::resident`'s, and the
//! two figures it answers with are pinned in `gpu::wire_tests`. What is proved here is the choice of
//! files: the artifact of the row the person sees, the directory it stands in, and nothing else.
//!
//! The supervisor runs on the synthetic host of the golden tests, so no card of the machine is
//! asked, and the backend is the testkit's fake server: no model of anyone's is started.

use super::protocol_golden_tests::synthetic_host;
use super::*;
use crate::testkit::TempDir;
use crate::testkit::backend::config_with_fake_server;
use serde_json::Value;
use std::path::Path;

/// A fake backend that says nothing and stays alive: the model key is set when the start is
/// accepted, and no test here waits on readiness.
const SILENT_SERVER: &str = "#!/usr/bin/env bash\nexec sleep 60\n";

/// A plane over a supervisor of the fake backend's catalog, with its published list already built.
fn served(dir: &TempDir) -> (Arc<ControlPlane>, Arc<Mutex<Supervisor>>) {
    let config = config_with_fake_server(dir, SILENT_SERVER);
    let supervisor = Arc::new(Mutex::new(Supervisor::with_host(
        config,
        None,
        false,
        None,
        synthetic_host(),
    )));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    (plane, supervisor)
}

/// The `local_path` the served model list carries for `key`: the same row the card reads.
fn served_path(plane: &ControlPlane, key: &str) -> Option<String> {
    let (code, body) = plane.read("/models").expect("the route exists");
    assert_eq!(code, 200);
    let list: Value = serde_json::from_str(&body).expect("the daemon answers JSON");
    list["models"]
        .as_array()?
        .iter()
        .find(|row| row["key"].as_str() == Some(key))?
        .get("local_path")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[test]
fn a_board_with_no_model_names_no_files_to_read() {
    let dir = TempDir::new("aa4-scope-idle");
    let (plane, supervisor) = served(&dir);
    assert_eq!(plane.model_files(&supervisor), None);
}

#[test]
fn the_reading_is_scoped_to_the_artifact_of_the_row_that_runs() {
    let dir = TempDir::new("aa4-scope");
    let (plane, supervisor) = served(&dir);
    supervisor
        .lock_recover()
        .start_fallback()
        .expect("the fake backend starts");
    let key = supervisor
        .lock_recover()
        .current_model_key()
        .expect("the start named the model it runs");
    let path =
        served_path(&plane, &key).expect("the row of the model that runs names its artifact");
    let files = plane
        .model_files(&supervisor)
        .expect("a running model with a local artifact has a scope");
    // The row's own file counts, and what lies beside it in its directory: a sharded model's parts,
    // its projector, its draft — the files the engine maps by name.
    assert!(
        files.holds(Path::new(&path)),
        "{path} is the row's artifact"
    );
    let directory = Path::new(&path)
        .parent()
        .expect("an artifact has a directory");
    assert!(files.holds(&directory.join("sibling-00002-of-00002.gguf")));
    // Nothing else: neither a file of another model's directory, nor the engine's own binary, nor
    // a cache of the run beside it.
    assert!(!files.holds(&directory.parent().unwrap().join("other-model/model.gguf")));
    assert!(!files.holds(&dir.join("fake-llama/build/bin/llama-server")));
    assert!(!files.holds(&dir.join("cache/test.gguf")));
}
