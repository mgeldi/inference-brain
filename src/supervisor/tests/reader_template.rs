//! The picture reader of an Edge0 start, through the supervisor: the start that states images
//! writes the `vision` object into the engine's launch template before the child is spawned, a
//! start that states none takes it out again, and a start that cannot find the reader program is
//! refused before the model that serves stops. The engine is a bash script (`edge0-infer`) in a
//! `runtimes` folder of the test's own, which the launcher is told is the product's
//! (`reader_template::use_runtimes`); the templates are copies of upstream's.

use super::*;
use crate::config::parse_config;
use crate::launcher::reader_template::use_runtimes;
use crate::testkit::backend::write_fake_server;
use crate::testkit::{isolate_cache_dirs, toml_path};

const TEMPLATE: &str = include_str!("../../../tests/fixtures/edge0/edge0-145b.json");
const KEY: &str = "edge0-test";
const READER_FILE: &str = "Edge0-145B-q3k/mmproj-BF16.gguf";

/// A world with one Edge0 row: `edge0-infer` logs the arguments it is started with and answers an
/// `inspect` with nothing, the install holds both templates and, when `reader_program`, the reader.
struct Rig {
    temp: TempDir,
    log: PathBuf,
}

impl Rig {
    fn new(reader_program: bool) -> Self {
        let temp = TempDir::new("supervisor-reader");
        let log = temp.join("launches.log");
        let rig = Self { temp, log };
        let runtime = rig.runtime();
        let script = format!(
            "#!/usr/bin/env bash\nif [ \"$1\" = inspect ]; then exit 0; fi\necho fake \"$@\" >> '{}'\nsleep 60\n",
            rig.log.display()
        );
        write_fake_server(&runtime.join("edge0-infer"), &script);
        for name in ["edge0-145b", "edge0-120b"] {
            rig.temp.write(
                format!("data/runtimes/edge0/0.2.0/edge0-strata/edge0/models/{name}.json"),
                TEMPLATE,
            );
        }
        if reader_program {
            let program = runtime.join("edge0-strata/build/strata-vision");
            write_fake_server(&program, "#!/bin/sh\n");
        }
        for member in crate::backend_kind::edge0::EDGE0_MODEL_FILES {
            rig.temp
                .write(format!("models/Edge0-145B-q3k/{member}"), b"");
        }
        rig.temp.write(format!("models/{READER_FILE}"), b"reader");
        rig
    }

    fn runtime(&self) -> PathBuf {
        self.temp.join("data/runtimes/edge0/0.2.0")
    }

    fn template(&self) -> PathBuf {
        self.runtime()
            .join("edge0-strata/edge0/models/edge0-145b.json")
    }

    fn supervisor(&self, args: &[&str]) -> Supervisor {
        let list: Vec<String> = args.iter().map(|arg| format!("{arg:?}")).collect();
        let catalog = format!(
            r#"
[settings]
default_model = "{KEY}"
model_dir = {models}
default_port = {port}
default_preset = "balanced"

[backends.edge0]
kind = "edge0"
program = {program}

[presets.balanced]
args = []

[[models]]
key = "{KEY}"
file = "Edge0-145B-q3k"
alias = "edge0_145b"
purpose = "test"
context = 65536
quant = "Q3_K"
kv = "int8"
backend = "edge0"
backend_kind = "edge0"
hint = "Synthetic fixture"
mmproj = "{READER_FILE}"
args = [{args}]
"#,
            models = crate::testkit::toml_path(&self.temp.join("models")),
            program = toml_path(&self.runtime().join("edge0-infer")),
            port = crate::test_ports::reserve_port(),
            args = list.join(", "),
        );
        let mut config = parse_config(&catalog).unwrap();
        isolate_cache_dirs(&mut config, &self.temp);
        Supervisor::with_terminal_output(config, None, false)
    }

    fn vision(&self) -> Option<serde_json::Value> {
        let text = fs::read_to_string(self.template()).unwrap();
        let template: serde_json::Value = serde_json::from_str(&text).unwrap();
        template.get("vision").cloned()
    }
}

fn request() -> LaunchRequest {
    LaunchRequest {
        model: KEY.to_owned(),
        preset: "balanced".to_owned(),
        port: Some(Port::from(crate::test_ports::reserve_port())),
        extra_args: Vec::new(),
    }
}

#[test]
fn a_start_that_states_images_writes_the_reader_before_the_child_is_spawned() {
    let rig = Rig::new(true);
    let _runtimes = use_runtimes(&rig.temp.join("data/runtimes"));
    let mut supervisor = rig.supervisor(&["--strata-arg", "--vision"]);
    supervisor
        .start_requested(request(), EventKind::Started)
        .unwrap();
    wait_for_file_contains(&rig.log, "fake serve");

    let vision = rig.vision().expect("the template names the reader");
    assert_eq!(
        vision["exe"],
        rig.runtime()
            .join("edge0-strata/build/strata-vision")
            .to_string_lossy()
            .as_ref()
    );
    assert_eq!(vision["gpu"], false);
    assert_eq!(vision["max_tokens"], 1024);
    let launched = fs::read_to_string(&rig.log).unwrap();
    assert!(
        launched.contains("--max-body-bytes 268435456"),
        "{launched}"
    );
}

#[test]
fn a_start_that_states_none_takes_the_reader_out_again() {
    let rig = Rig::new(true);
    let _runtimes = use_runtimes(&rig.temp.join("data/runtimes"));
    let mut on = rig.supervisor(&["--strata-arg", "--vision"]);
    on.start_requested(request(), EventKind::Started).unwrap();
    wait_for_file_contains(&rig.log, "fake serve");
    assert!(rig.vision().is_some());
    drop(on);

    let mut off = rig.supervisor(&[]);
    off.start_requested(request(), EventKind::Started).unwrap();
    wait_until("the template is upstream's again", PATIENCE, || {
        rig.vision().is_none()
    });
    assert_eq!(fs::read_to_string(rig.template()).unwrap(), TEMPLATE);
}

#[test]
fn a_start_without_the_reader_program_is_refused_and_writes_nothing() {
    let rig = Rig::new(false);
    let _runtimes = use_runtimes(&rig.temp.join("data/runtimes"));
    let mut supervisor = rig.supervisor(&["--strata-arg", "--vision"]);
    let error = supervisor
        .start_requested(request(), EventKind::Started)
        .unwrap_err();
    assert!(
        error.to_string().contains("no picture reader program"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(rig.template()).unwrap(), TEMPLATE);
    assert!(!rig.log.exists(), "nothing was spawned");
}

#[test]
fn an_install_the_product_did_not_make_is_never_written() {
    let rig = Rig::new(true);
    let _runtimes = use_runtimes(&rig.temp.join("elsewhere/runtimes"));
    let mut supervisor = rig.supervisor(&["--strata-arg", "--vision"]);
    supervisor
        .start_requested(request(), EventKind::Started)
        .unwrap();
    wait_for_file_contains(&rig.log, "fake serve");
    assert_eq!(fs::read_to_string(rig.template()).unwrap(), TEMPLATE);
}
