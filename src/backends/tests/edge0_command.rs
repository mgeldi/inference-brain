//! The Edge0 adapter's command: `edge0-infer serve` with the folder, the alias, the loopback host,
//! the port Inference Brain assigns and the row's context, the host's GPU as `--device cuda:<n>`
//! unless a source names a device, and the sources' `--model-option` and `--strata-arg` words in
//! their order. Synthetic: the program is a placeholder and nothing is started.

use super::request;
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, parse_config};
use crate::launch::LaunchError;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use crate::testkit::isolate_cache_dirs;

const KEY: &str = "edge0-test";

const CATALOG: &str = r#"
[settings]
default_model = "edge0-test"
model_dir = "/synthetic/models"
default_port = 18080
default_preset = "balanced"

[backends.edge0]
kind = "edge0"
program = "/bin/true"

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
args = ["--model-option", "du=q8", "--model-option", "ple-io=direct", "--strata-arg", "--vram-reserve-mib", "--strata-arg", "2048"]
"#;

/// A catalog with one Edge0 row, the profile of the brief's start: Q8 projections, the embedding
/// table read from the disk, 2048 MiB of VRAM left free.
pub(super) fn catalog(root: &TempDir) -> Config {
    let mut config = parse_config(CATALOG).unwrap();
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, root);
    config
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

#[test]
fn serve_gets_the_folder_alias_loopback_port_and_context_then_the_row() {
    let root = TempDir::new("edge0-command");
    let config = catalog(&root);
    let command = build_command(&config, &request(KEY, "balanced", Some(18123), &[])).unwrap();
    let folder = root.join("models").join("Edge0-145B-q3k");
    let mut expected = strings(&["serve", "--model"]);
    expected.push(folder.display().to_string());
    expected.extend(strings(&[
        "--alias",
        "edge0_145b",
        "--host",
        "127.0.0.1",
        "--port",
        "18123",
        "--context",
        "65536",
        "--model-option",
        "du=q8",
        "--model-option",
        "ple-io=direct",
        "--strata-arg",
        "--vram-reserve-mib",
        "--strata-arg",
        "2048",
    ]));
    assert_eq!(command.args, expected);
    assert_eq!(command.port.get(), 18123);
}

#[test]
fn the_hosts_gpu_becomes_a_cuda_device_unless_a_source_names_one() {
    let root = TempDir::new("edge0-device");
    let mut config = catalog(&root);
    config.host.gpu = Some(1);
    let command = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    let at = command
        .args
        .iter()
        .position(|arg| arg == "--device")
        .unwrap();
    assert_eq!(command.args[at + 1], "cuda:1");

    let named = build_command(
        &config,
        &request(KEY, "balanced", None, &["--device", "cuda:0"]),
    )
    .unwrap();
    let devices: Vec<_> = named
        .args
        .iter()
        .enumerate()
        .filter(|(_, arg)| *arg == "--device")
        .map(|(at, _)| named.args[at + 1].clone())
        .collect();
    assert_eq!(devices, ["cuda:0"]);
}

#[test]
fn the_options_the_adapter_owns_are_refused_in_every_source() {
    let root = TempDir::new("edge0-reserved");
    let config = catalog(&root);
    for option in ["--port", "--host", "--alias", "--context", "--api-key-file"] {
        let error =
            build_command(&config, &request(KEY, "balanced", None, &[option, "x"])).unwrap_err();
        assert!(
            matches!(error, LaunchError::ReservedOption { .. }),
            "{option}: {error:?}"
        );
    }
    let error =
        build_command(&config, &request(KEY, "balanced", None, &["-c", "4096"])).unwrap_err();
    assert!(
        matches!(error, LaunchError::LlamaOnlyOption { .. }),
        "{error:?}"
    );
}

/// The value after the last `--strata-arg --vram-reserve-mib`, and the `--model-option` words.
fn steady_settings(args: &[String]) -> (Option<String>, Vec<String>) {
    let reserve = args
        .windows(4)
        .rev()
        .find(|w| w[0] == "--strata-arg" && w[1] == "--vram-reserve-mib" && w[2] == "--strata-arg")
        .map(|w| w[3].clone());
    let options = args
        .windows(2)
        .filter(|w| w[0] == "--model-option")
        .map(|w| w[1].clone())
        .collect();
    (reserve, options)
}

#[test]
fn a_bare_row_launches_with_the_steady_settings_and_a_stated_one_wins() {
    // N2 of build A's acceptance: an own Edge0 folder row (no arguments) launched without the
    // reserve and the safe options the released model's row states.
    let root = TempDir::new("edge0-steady");
    let mut config = catalog(&root);
    config.models[0].args = Vec::new();
    let bare = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    assert_eq!(
        steady_settings(&bare.args),
        (
            Some("4096".to_owned()),
            strings(&["du=q8", "ple-io=direct"])
        )
    );

    // The row states the projections and the reserve: those are its own, the table is supplied.
    config.models[0].args = strings(&[
        "--model-option",
        "du=q4",
        "--strata-arg",
        "--vram-reserve-mib",
        "--strata-arg",
        "3000",
    ]);
    let stated = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    let (reserve, options) = steady_settings(&stated.args);
    assert_eq!(reserve.as_deref(), Some("3000"));
    assert_eq!(options, strings(&["ple-io=direct", "du=q4"]));

    // A request that states the table keeps it; the row's own reserve stands.
    let ram = build_command(
        &config,
        &request(KEY, "balanced", None, &["--model-option", "ple-io=ram"]),
    )
    .unwrap();
    let (_, options) = steady_settings(&ram.args);
    assert_eq!(options, strings(&["du=q4", "ple-io=ram"]));
}

/// A launch of an Edge0 row reads images when the command states the engine's `--vision` behind
/// `--strata-arg` and the row names a reader; this row states neither, so `/models` says `vision:
/// false` and the gateway refuses a picture in its own words (`inference_gateway::routing::vision`).
/// Until the launch work reads the wrapped flag, no Edge0 launch reads images.
#[test]
fn an_edge0_row_that_states_no_images_reads_none_and_the_launch_says_so() {
    let root = TempDir::new("edge0-vision");
    let config = catalog(&root);
    let plan = LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request(KEY, "balanced", None, &[]),
        LaunchRole::Preview,
    )
    .unwrap();
    assert_eq!(crate::launch::vision::reads(&plan), Some(false));
}
