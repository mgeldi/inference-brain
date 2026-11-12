//! The crash bundle is published as one directory: a reader finds no bundle or a complete one,
//! and every file in it is private to the user.
use super::*;
use crate::supervisor::crash_bundle::publish;
use std::os::unix::fs::PermissionsExt;

const FILES: [(&str, &[u8]); 3] = [
    ("metadata.json", b"{\"kind\":\"model_exited_unexpected\"}"),
    ("raw-logs.json", b"{\"lines\":[\"cuda oom\"]}"),
    ("events.json", b"{\"events\":[]}"),
];

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// The entries of `dir`, sorted; `hidden` says whether to list the dot-prefixed ones.
fn entries(dir: &Path, hidden: bool) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.') == hidden)
        .collect();
    names.sort();
    names
}

#[test]
fn crash_bundle_files_are_private() {
    let temp = TempDir::new("crash-bundle-private");
    let log_dir = temp.join("logs");
    let config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'model died with cuda oom' >&2\nsleep 0.05\nexit 42\n",
    );
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output_and_log_dir(
        config,
        None,
        false,
        Some(log_dir.clone()),
    )));
    supervisor.lock_recover().start_fallback().unwrap();
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));

    let bundle = wait_for_crash_bundle(&log_dir, "model died with cuda oom");

    for (name, _) in FILES {
        assert_eq!(mode_of(&bundle.join(name)), 0o600, "{name}");
    }
    assert_eq!(mode_of(&bundle), 0o700);
    assert_eq!(mode_of(&log_dir.join("crashes")), 0o700);
    let crashes = log_dir.join("crashes");
    assert_eq!(entries(&crashes, false).len(), 1);
    assert!(
        entries(&crashes, true).is_empty(),
        "the staging directory was left behind"
    );
}

#[test]
fn crash_bundle_appears_complete_or_not_at_all() {
    let temp = TempDir::new("crash-bundle-atomic");
    let crashes = temp.join("logs/crashes");
    let bundle = crashes.join("1-dense-test-pid2");
    let mut written = 0;

    publish(
        &bundle,
        &FILES.map(|(name, bytes)| (name, bytes)),
        |staging| {
            written += 1;
            // Between two files only the hidden staging directory exists, and it holds what has
            // been written so far: the bundle itself is not there yet.
            assert!(
                !bundle.exists(),
                "the bundle was visible after {written} file(s)"
            );
            assert!(entries(&crashes, false).is_empty());
            assert_eq!(entries(staging, false).len(), written);
        },
    )
    .unwrap();

    assert_eq!(written, FILES.len());
    for (name, bytes) in FILES {
        assert_eq!(fs::read(bundle.join(name)).unwrap(), bytes, "{name}");
    }
    assert_eq!(entries(&crashes, false), ["1-dense-test-pid2"]);
    assert!(entries(&crashes, true).is_empty());
}

#[test]
fn a_crash_bundle_that_cannot_be_published_leaves_nothing_behind() {
    let temp = TempDir::new("crash-bundle-collision");
    let crashes = temp.join("logs/crashes");
    let bundle = crashes.join("1-dense-test-pid2");
    temp.write("logs/crashes/1-dense-test-pid2/earlier.json", b"{}");

    let error = publish(&bundle, &FILES.map(|(name, bytes)| (name, bytes)), |_| {});

    assert!(error.is_err());
    assert_eq!(entries(&crashes, false), ["1-dense-test-pid2"]);
    assert_eq!(entries(&bundle, false), ["earlier.json"]);
    assert!(
        entries(&crashes, true).is_empty(),
        "the staging directory stayed"
    );
}

/// A server that still runs after its native engine is gone (`startup.state` is `unavailable`)
/// serves nothing and holds its port: the watchdog ends it and writes the crash bundle a death
/// would have written.
#[test]
fn a_primary_whose_engine_is_gone_is_ended_like_a_crash() {
    let temp = TempDir::new("crash-bundle-engine-gone");
    let log_dir = temp.join("logs");
    let config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\n\
         echo 'main: starting the main loop...' >&2\n\
         echo 'srv  update_slots: all slots are idle' >&2\n\
         echo 'native engine failed: cuda error' >&2\n\
         exec sleep 60\n",
    );
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir.clone()));
    supervisor.start_fallback().unwrap();
    let progress = Arc::clone(supervisor.primary.startup.as_ref().unwrap());
    wait_for("the ready launch", PATIENCE, || {
        (progress.lock_recover().snapshot().state == StartupState::Ready).then_some(())
    });
    progress
        .lock_recover()
        .observe_http_unavailable("native engine unavailable: /health reports loaded=false".into());

    supervisor.recover_exited_model("test");

    wait_for_crash_bundle(&log_dir, "native engine failed: cuda error");
    assert!(
        !supervisor.primary.is_running(),
        "the server was left running"
    );
    let status: serde_json::Value = serde_json::from_str(&supervisor.status_json()).unwrap();
    assert_eq!(
        status["state"], "stopped",
        "the status still reports the ended server"
    );
    assert!(supervisor.events_json().contains("model_exited_unexpected"));
}
