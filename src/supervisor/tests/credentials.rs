//! The supervisor reads a backend's `@credential:` values when it starts it, from a fake
//! `secret-tool`; the real keyring is never reached. The backends are bash scripts that say what
//! their environment held, never the value itself.

use super::*;
use crate::testkit::credentials::FakeSecretTool;
use crate::testkit::wait_for_file_contains;

const SECRET: &str = "fake-secret-value";

fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(0)),
        extra_args: Vec::new(),
    }
}

/// A catalog whose `dense-test` model is given `HF_TOKEN=@credential:hf-token`, started by a
/// server that writes to `seen` whether it got the secret.
fn config_with_credential(temp: &TempDir, seen: &Path) -> Config {
    let script = format!(
        "#!/usr/bin/env bash\nif [ \"$HF_TOKEN\" = '{SECRET}' ]; then echo resolved > '{seen}'; else echo unresolved > '{seen}'; fi\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nsleep 60\n",
        seen = seen.display()
    );
    let mut config = config_with_fake_server(temp, &script);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "dense-test")
        .unwrap();
    model.env = vec![("HF_TOKEN".into(), "@credential:hf-token".into())];
    config
}

#[test]
fn the_backend_of_a_start_gets_the_secret_not_the_marker() {
    let temp = TempDir::new("supervisor");
    let seen = temp.join("seen");
    let keyring = FakeSecretTool::install(&temp, &[("hf-token", SECRET)]);
    let mut supervisor =
        Supervisor::with_terminal_output(config_with_credential(&temp, &seen), None, false);

    supervisor
        .start_requested(request("dense-test"), EventKind::Started)
        .unwrap();

    wait_for_file_contains(&seen, "resolved");
    assert_eq!(keyring.asked_for(), ["hf-token"]);
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_credential_that_cannot_be_read_stops_the_start_and_the_error_names_it() {
    let temp = TempDir::new("supervisor");
    let seen = temp.join("seen");
    let _keyring = FakeSecretTool::install(&temp, &[]);
    let mut supervisor =
        Supervisor::with_terminal_output(config_with_credential(&temp, &seen), None, false);

    let error = supervisor
        .start_requested(request("dense-test"), EventKind::Started)
        .unwrap_err();

    assert!(
        matches!(&error, SupervisorError::Credential(_)),
        "{error:?}"
    );
    assert!(error.to_string().contains("`hf-token`"), "{error}");
    assert!(!error.to_string().contains(SECRET));
    assert!(!seen.exists(), "the backend was started without its secret");
    assert!(!supervisor.primary.is_running());
}
