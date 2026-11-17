//! `ib launch` of an Edge0 row that states images: the process it runs is started after the engine's
//! launch template names the reader, as the daemon's spawn does, and `ib dry-run`'s plan writes
//! nothing. The engine is a placeholder file in a `runtimes` folder of the test's own, which the
//! launcher is told is the product's; nothing is started.
use crate::cli::launch::{foreground_process, preview};
use crate::config::parse_config;
use crate::launch::LaunchRequest;
use crate::launcher::reader_template::use_runtimes;
use crate::testkit::{TempDir, isolate_cache_dirs, toml_path};
use std::fs;

const TEMPLATE: &str = include_str!("../../../tests/fixtures/edge0/edge0-145b.json");
const READER_FILE: &str = "Edge0-145B-q3k/mmproj-BF16.gguf";

#[test]
fn ib_launch_makes_the_template_what_the_start_needs_and_a_dry_run_does_not() {
    let temp = TempDir::new("cli-launch-reader");
    let runtime = temp.join("data/runtimes/edge0/0.2.0");
    let template = temp.write(
        "data/runtimes/edge0/0.2.0/edge0-strata/edge0/models/edge0-145b.json",
        TEMPLATE,
    );
    temp.write("data/runtimes/edge0/0.2.0/edge0-infer", b"serve");
    temp.write(format!("models/{READER_FILE}"), b"reader");
    let catalog = format!(
        r#"
[settings]
default_model = "edge0-test"
model_dir = {models}
default_port = 18080
default_preset = "balanced"

[backends.edge0]
kind = "edge0"
program = {program}

[presets.balanced]
args = []

[[models]]
key = "edge0-test"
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
args = ["--strata-arg", "--vision"]
"#,
        models = toml_path(&temp.join("models")),
        program = toml_path(&runtime.join("edge0-infer")),
    );
    let mut config = parse_config(&catalog).unwrap();
    isolate_cache_dirs(&mut config, &temp);
    let _runtimes = use_runtimes(&temp.join("data/runtimes"));
    let request = LaunchRequest {
        model: "edge0-test".to_owned(),
        preset: "balanced".to_owned(),
        port: None,
        extra_args: Vec::new(),
    };

    // `ib dry-run` resolves the plan and prints it: the template stays upstream's.
    let plan = preview(&config, &request).unwrap();
    assert_eq!(fs::read_to_string(&template).unwrap(), TEMPLATE);

    // `ib launch` makes the process of the same plan, and the template names the reader first.
    foreground_process(&config, &plan).unwrap();
    let written: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&template).unwrap()).unwrap();
    assert_eq!(written["vision"]["gpu"], false);
    assert_eq!(written["vision"]["max_tokens"], 1024);
}
