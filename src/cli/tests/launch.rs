//! What `ib launch` would run: the backend with its `@credential:` values resolved, read from a
//! fake `secret-tool`. The real binary is run against the same in `tests/launch_credentials.rs`.
use crate::backend_kind::BackendKind;
use crate::cli::error::CliError;
use crate::cli::launch::foreground_process;
use crate::config::{Config, parse_config};
use crate::credentials::CredentialError;
use crate::launch::LaunchCommand;
use crate::testkit::credentials::FakeSecretTool;
use crate::testkit::{TempDir, plan_of};
use crate::units::Port;
use std::ffi::OsStr;

fn catalog() -> Config {
    parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap()
}

fn command_with_credential() -> LaunchCommand {
    LaunchCommand {
        program: "/opt/serve".into(),
        args: vec!["--port".into(), "8081".into()],
        env: vec![
            ("HF_TOKEN".into(), "@credential:hf-token".into()),
            ("CUDA_DEVICE_ORDER".into(), "PCI_BUS_ID".into()),
        ],
        model_key: "m".into(),
        port: Port::from(8081),
        backend: BackendKind::LlamaCpp,
        backend_label: "llama.cpp".into(),
    }
}

#[test]
fn the_process_ib_launch_runs_has_the_secret_in_its_environment_not_the_marker() {
    let temp = TempDir::new("cli-launch");
    let _keyring = FakeSecretTool::install(&temp, &[("hf-token", "fake-secret-value")]);

    let process = foreground_process(&catalog(), &plan_of(&command_with_credential())).unwrap();

    // `Command` keeps its environment sorted by name.
    let env: Vec<_> = process.get_envs().collect();
    assert_eq!(
        env,
        [
            (
                OsStr::new("CUDA_DEVICE_ORDER"),
                Some(OsStr::new("PCI_BUS_ID"))
            ),
            (
                OsStr::new("HF_TOKEN"),
                Some(OsStr::new("fake-secret-value"))
            ),
        ]
    );
    assert_eq!(process.get_program(), "/opt/serve");
    assert_eq!(process.get_args().collect::<Vec<_>>(), ["--port", "8081"]);
}

#[test]
fn a_credential_that_cannot_be_read_fails_the_launch_and_the_error_names_it() {
    let temp = TempDir::new("cli-launch");
    let _keyring = FakeSecretTool::install(&temp, &[]);

    let error = foreground_process(&catalog(), &plan_of(&command_with_credential())).unwrap_err();

    assert!(
        matches!(&error, CliError::Credential(CredentialError::Missing { name }) if name == "hf-token"),
        "{error}"
    );
    assert!(error.to_string().contains("`hf-token`"), "{error}");
}
