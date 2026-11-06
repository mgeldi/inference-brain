//! What `ib dry-run --effective` prints: the plan of a daemon start with the decorations that
//! need no daemon (S0, S2) and the physical stage (S6), and nothing of the cache, the request log
//! or the stage directory (S1, S3, S4, S5). The real binary is run by `tests/cli_dry_run_effective.rs`.
use crate::backends::adapter::adapter;
use crate::cli::error::CliError;
use crate::cli::launch::{effective_plan, note_lines, preview};
use crate::config::{Config, parse_config};
use crate::inference_gateway::private_port;
use crate::launch::LaunchRequest;
use crate::testkit::{TempDir, isolate_cache_dirs};
use crate::units::Port;

fn fixture(temp: &TempDir) -> Config {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    config
}

fn ask(model: &str, extra: &[&str]) -> LaunchRequest {
    LaunchRequest {
        model: model.into(),
        preset: "balanced".into(),
        port: None,
        extra_args: extra.iter().map(ToString::to_string).collect(),
    }
}

/// The command line `dry-run --effective` prints for `request`.
fn effective_preview(config: &Config, request: &LaunchRequest) -> Result<String, CliError> {
    effective_plan(config, request).map(|plan| plan.command().to_string())
}

/// The command line `dry-run` prints for `request`.
fn plain_preview(
    config: &Config,
    request: &LaunchRequest,
) -> Result<String, crate::launch::LaunchError> {
    preview(config, request).map(|plan| plan.built().to_string())
}

/// The words of a printed command line (the fixtures have no quoted word).
fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

#[test]
fn every_engine_ends_on_the_loopback_and_the_private_port() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);
    let private = private_port(config.settings.default_port)
        .unwrap()
        .to_string();
    assert!(!config.models.is_empty());
    for model in &config.models {
        let line = effective_preview(&config, &ask(&model.key, &[])).unwrap();
        let listen = adapter(model.backend_kind()).spec().listen;
        let words = words(&line);
        assert_eq!(
            words[words.len() - 4..],
            [
                listen.host_flag,
                "127.0.0.1",
                listen.port_flag,
                private.as_str()
            ],
            "{}: {line}",
            model.key
        );
        for flag in [listen.host_flag, listen.port_flag] {
            assert_eq!(
                words.iter().filter(|word| **word == flag).count(),
                1,
                "{}: {flag} once",
                model.key
            );
        }
    }
}

#[test]
fn the_private_port_follows_the_requested_port() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);
    let mut request = ask("llama-test", &[]);
    request.port = Some(Port::from(9000));

    let line = effective_preview(&config, &request).unwrap();

    assert!(line.ends_with("--host 127.0.0.1 --port 19000"), "{line}");
}

#[test]
fn a_row_that_listens_on_all_interfaces_is_rewritten_to_the_loopback() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);
    let request = ask("llama-test", &["--host", "0.0.0.0", "--port=7777"]);

    let plain = plain_preview(&config, &request).unwrap();
    let effective = effective_preview(&config, &request).unwrap();

    assert!(plain.contains("--host 0.0.0.0") && plain.contains("--port=7777"));
    assert!(
        !effective.contains("0.0.0.0") && !effective.contains("7777"),
        "{effective}"
    );
    assert!(
        effective.ends_with("--host 127.0.0.1 --port 18081"),
        "{effective}"
    );
}

#[test]
fn llama_cpp_gets_the_metrics_flag_before_the_listen_options_and_the_rest_do_not() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);
    for model in &config.models {
        let line = effective_preview(&config, &ask(&model.key, &[])).unwrap();
        let words = words(&line);
        let metrics = words.iter().filter(|word| **word == "--metrics").count();
        let wants = adapter(model.backend_kind()).spec().launch.metrics_flag;
        assert_eq!(
            metrics,
            usize::from(wants.is_some()),
            "{}: {line}",
            model.key
        );
        if let Some(flag) = wants {
            assert_eq!(
                words[words.len() - 5],
                flag,
                "{}: before the host",
                model.key
            );
        }
    }
}

#[test]
fn a_launch_that_names_the_metrics_flag_has_it_once_and_last() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);

    let line =
        effective_preview(&config, &ask("llama-test", &["--metrics", "--no-warmup"])).unwrap();

    let words = words(&line);
    assert_eq!(
        words.iter().filter(|word| **word == "--metrics").count(),
        1,
        "{line}"
    );
    assert_eq!(words[words.len() - 5], "--metrics", "{line}");
    assert!(words.contains(&"--no-warmup"), "{line}");
}

#[test]
fn the_staging_transport_option_is_taken_out_and_no_cache_option_is_added() {
    let temp = TempDir::new("cli-dry-run-effective");
    let mut config = fixture(&temp);
    config.settings.prompt_cache = true;
    let request = ask(
        "llama-test",
        &["--slot-save-stage-path", "/synthetic/stage"],
    );

    let plain = plain_preview(&config, &request).unwrap();
    let effective = effective_preview(&config, &request).unwrap();

    assert!(plain.contains("--slot-save-stage-path"), "{plain}");
    assert!(!effective.contains("--slot-save-stage-path"), "{effective}");
    // The slot path the adapter renders for an enabled cache is the built command's; the
    // conversation slot path, the stage directory and the strip of a failed cache are the
    // daemon's, so the option stands exactly as often as in the built command.
    let count = |line: &str| {
        words(line)
            .iter()
            .filter(|word| **word == "--slot-save-path")
            .count()
    };
    assert_eq!((count(&plain), count(&effective)), (1, 1), "{effective}");
}

#[test]
fn a_request_log_and_a_stage_directory_need_the_daemon_and_are_not_shown() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);

    let ninfer = effective_preview(&config, &ask("ninfer-test", &[])).unwrap();

    assert!(
        !ninfer.contains("--request-log-jsonl") && !ninfer.contains("--log-stats-interval-ms"),
        "{ninfer}"
    );
}

#[test]
fn a_port_the_gateway_cannot_publish_is_refused_with_its_own_text() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);
    let mut request = ask("llama-test", &[]);
    request.port = Some(Port::from(0));

    let error = effective_preview(&config, &request).unwrap_err();

    assert_eq!(error.to_string(), "public inference port must be nonzero");
}

#[test]
fn what_the_adapter_refuses_is_refused_in_the_same_words() {
    let temp = TempDir::new("cli-dry-run-effective");
    let config = fixture(&temp);
    let request = ask("nothere", &[]);

    assert_eq!(
        effective_preview(&config, &request)
            .unwrap_err()
            .to_string(),
        plain_preview(&config, &request).unwrap_err().to_string()
    );
}

#[test]
fn the_notes_of_an_effective_plan_are_the_notes_of_a_dry_run_and_come_with_the_plan_once() {
    let temp = TempDir::new("cli-dry-run-effective");
    let mut config = fixture(&temp);
    let ignored = ["--tensor-parallel-size", "2"].map(String::from).to_vec();
    config.presets.insert("tp".into(), ignored);
    let mut request = ask("vllm-test", &[]);
    request.preset = "tp".into();

    let effective = note_lines(&effective_plan(&config, &request).unwrap());
    let plain = note_lines(&preview(&config, &request).unwrap());

    assert_eq!(effective.len(), 1, "{effective:?}");
    assert_eq!(effective, plain);
    // Nothing is printed while the plan is made: the command prints the lines, once.
    let quiet = ask("llama-test", &[]);
    assert!(note_lines(&effective_plan(&config, &quiet).unwrap()).is_empty());
}
