//! What `ib dry-run` prints: the command exactly as the adapter renders it, one shell-quoted line,
//! read off the launch plan. The oracle is the adapter called directly: `build_command` is the
//! plan's own built command, so it could not tell the plan from itself.
use crate::backends::tests::adapter_resolution::through_the_registry;
use crate::cli::launch::preview;
use crate::config::{Config, parse_config};
use crate::launch::LaunchRequest;
use crate::testkit::TempDir;
use crate::testkit::isolate_cache_dirs;

fn fixture(temp: &TempDir) -> Config {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    config
}

fn ask(model: &str, preset: &str, extra: &[&str]) -> LaunchRequest {
    LaunchRequest {
        model: model.into(),
        preset: preset.into(),
        port: None,
        extra_args: extra.iter().map(ToString::to_string).collect(),
    }
}

/// The two literal lines name Unix paths (`/bin/true`, `/`-joined directories).
#[cfg(unix)]
#[test]
fn dry_run_output_is_unchanged() {
    let temp = TempDir::new("cli-dry-run");
    let config = fixture(&temp);
    let models = temp.path().display().to_string();
    assert_eq!(
        preview(&config, &ask("vllm-test", "balanced", &[]))
            .unwrap()
            .built()
            .to_string(),
        "/bin/true serve example/model --host 127.0.0.1 --port 8081 --served-model-name vllm-test --max-model-len 4096"
    );
    assert_eq!(
        preview(
            &config,
            &ask("ninfer-test", "balanced", &["--note", "two words"])
        )
        .unwrap()
        .built()
        .to_string(),
        format!(
            "/bin/true {models}/models/test.ninfer --host 127.0.0.1 --port 8081 \
             --model-id ninfer-test --max-context 4096 --kv-capacity 4096 --note 'two words'"
        )
    );
}

#[test]
fn dry_run_prints_what_the_adapter_renders_for_every_fixture_model() {
    let temp = TempDir::new("cli-dry-run-adapter");
    let config = fixture(&temp);
    assert!(!config.models.is_empty());
    for model in &config.models {
        let request = ask(&model.key, "balanced", &[]);
        assert_eq!(
            preview(&config, &request).unwrap().built().to_string(),
            through_the_registry(&config, &request).unwrap().to_string(),
            "{}",
            model.key
        );
    }
}

#[test]
fn dry_run_refuses_what_the_adapter_refuses_with_the_same_text() {
    let temp = TempDir::new("cli-dry-run-errors");
    let config = fixture(&temp);
    for request in [
        ask("nothere", "balanced", &[]),
        ask("llama-test", "no-such-preset", &[]),
    ] {
        assert_eq!(
            preview(&config, &request).unwrap_err().to_string(),
            through_the_registry(&config, &request)
                .unwrap_err()
                .to_string(),
            "{}",
            request.model
        );
    }
}
