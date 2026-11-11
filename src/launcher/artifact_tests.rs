//! Portable launch-artifact validation with existing executables and synthetic model files.

use super::*;
use crate::testkit::TempDir;
use std::fs;

fn available_launch() -> (TempDir, Config, LaunchRequest) {
    let directory = TempDir::new("launcher");
    let mut config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    for runtime in config.backends.values_mut() {
        runtime.program = std::env::current_exe().unwrap();
    }
    config.settings.model_dir = directory.path().to_path_buf();
    fs::write(directory.join("test.gguf"), b"weights").unwrap();
    let request = fallback_request(&config);
    (directory, config, request)
}

#[test]
fn launch_validation_rejects_missing_effective_artifact_arguments() {
    for option in [
        "-m",
        "--model",
        "--mmproj",
        "-mm",
        "-md",
        "--model-draft",
        "--lora",
        "--control-vector",
        "--chat-template-file",
        "--grammar-file",
    ] {
        for inline in [false, true] {
            assert_missing_artifact_refused(option, inline);
        }
    }
}

fn assert_missing_artifact_refused(option: &str, inline: bool) {
    let (directory, config, mut request) = available_launch();
    let missing = directory.join("missing.gguf").display().to_string();
    request.extra_args = if inline {
        vec![format!("{option}={missing}")]
    } else {
        vec![option.to_string(), missing.clone()]
    };
    let command = build_command(&config, &request).unwrap();
    let error = validate_launch(&config, &command)
        .expect_err(&format!("accepted missing {option}, inline={inline}"))
        .to_string();
    assert!(error.contains(&missing), "{error}");
}

#[test]
fn launch_validation_uses_last_single_artifact_and_every_adapter() {
    let (directory, mut config, mut request) = available_launch();
    let available = directory.join("test.gguf").display().to_string();
    config.models[0].file = "unused-missing.gguf".to_string();
    config.models[0].mmproj = Some("unused-missing-projector.gguf".to_string());
    request.extra_args = vec![
        format!("--model={available}"),
        "--mmproj".to_string(),
        available.clone(),
    ];
    validate_launch(&config, &build_command(&config, &request).unwrap()).unwrap();
    request.extra_args.extend([
        "--lora".to_string(),
        "missing-adapter.gguf".to_string(),
        format!("--lora={available}"),
    ]);
    assert!(
        validate_launch(&config, &build_command(&config, &request).unwrap())
            .unwrap_err()
            .to_string()
            .contains("missing-adapter.gguf")
    );
}

#[test]
fn launch_validation_rejects_missing_artifact_option_values() {
    for args in [
        vec!["--model"],
        vec!["--mmproj="],
        vec!["--model-draft", "--metrics"],
    ] {
        let (_directory, config, mut request) = available_launch();
        request.extra_args = args.iter().map(|value| value.to_string()).collect();
        let error = validate_launch(&config, &build_command(&config, &request).unwrap())
            .unwrap_err()
            .to_string();
        assert!(error.contains("requires a value"), "{error}");
    }
}

#[test]
fn launch_validation_checks_all_split_model_shards() {
    let (directory, mut config, request) = available_launch();
    config.models[0].file = "model-00001-of-00002.gguf".to_string();
    fs::write(directory.join(&config.models[0].file), b"first shard").unwrap();
    let command = build_command(&config, &request).unwrap();
    assert!(
        validate_launch(&config, &command)
            .unwrap_err()
            .to_string()
            .contains("model-00002-of-00002.gguf")
    );
    fs::write(directory.join("model-00002-of-00002.gguf"), b"second shard").unwrap();
    validate_launch(&config, &command).unwrap();
}

#[test]
fn launch_validation_checks_local_vllm_references_and_tokenizers() {
    let (directory, mut config, mut request) = available_launch();
    request.model = "vllm-test".to_string();
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == request.model)
        .unwrap();
    model.model_ref = Some(directory.join("local-model").display().to_string());
    assert!(validate_launch(&config, &build_command(&config, &request).unwrap()).is_err());
    fs::create_dir(directory.join("local-model")).unwrap();
    validate_launch(&config, &build_command(&config, &request).unwrap()).unwrap();
    request.extra_args = vec![format!(
        "--tokenizer={}/missing-tokenizer",
        directory.path().display()
    )];
    assert!(
        validate_launch(&config, &build_command(&config, &request).unwrap())
            .unwrap_err()
            .to_string()
            .contains("missing-tokenizer")
    );
    request.extra_args = vec!["--tokenizer=example/tokenizer".to_string()];
    validate_launch(&config, &build_command(&config, &request).unwrap()).unwrap();
}

#[test]
fn launch_validation_checks_the_configured_projector() {
    let (_directory, mut config, request) = available_launch();
    config.models[0].mmproj = Some("missing-projector.gguf".to_string());
    let command = build_command(&config, &request).unwrap();
    assert!(
        validate_launch(&config, &command)
            .unwrap_err()
            .to_string()
            .contains("missing mmproj")
    );
}
