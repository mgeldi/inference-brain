//! Applying a recommendation changes the live configuration first and publishes the catalog
//! second. The live configuration goes back exactly when nothing was published.
use super::tests::apply_test_fixture;
use super::*;
use crate::platform::fs::injection::{fail_directory_sync, observe_staged};
use crate::sync::LockExt;
use crate::testkit::TempDir;
use std::fs;
use std::os::unix::fs::PermissionsExt;

fn live_context(supervisor: &Arc<Mutex<Supervisor>>) -> u32 {
    supervisor
        .lock_recover()
        .config_snapshot()
        .model("target")
        .unwrap()
        .context
}

#[test]
fn a_refused_publication_puts_the_live_configuration_back() {
    let temp = TempDir::new("context-apply-refused");
    let (config_path, supervisor, manager) = apply_test_fixture(&temp);
    let original = fs::read_to_string(&config_path).unwrap();
    // The catalog is validated and the live configuration replaced; then the directory turns
    // read-only just before the staged copy is renamed over the catalog.
    let directory = temp.path().to_path_buf();
    let observer = observe_staged(move |_| {
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o500)).unwrap();
    });

    let result = manager.apply_last_recommendation_json(&config_path, &supervisor);

    drop(observer);
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
    if result.is_ok() {
        // Only a user the permission bits do not bind (root) can publish into that directory.
        return crate::testkit::skip("directory permissions do not bind this user");
    }
    let error = result.unwrap_err();
    assert!(matches!(error, ProbeError::ConfigEdit(_)), "{error:?}");
    assert!(error.to_string().starts_with("publish config: "), "{error}");
    assert_eq!(fs::read_to_string(&config_path).unwrap(), original);
    assert_eq!(live_context(&supervisor), 2222, "the live context stayed");
}

#[test]
fn a_catalog_published_without_a_directory_sync_keeps_the_new_live_configuration() {
    let temp = TempDir::new("context-apply-published");
    let (config_path, supervisor, manager) = apply_test_fixture(&temp);

    let injection = fail_directory_sync();
    let result = manager.apply_last_recommendation_json(&config_path, &supervisor);
    drop(injection);

    let error = result.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("directory synchronization failed"),
        "{error}"
    );
    assert!(
        fs::read_to_string(&config_path)
            .unwrap()
            .contains("context = 73728"),
        "the catalog on disk has the new context"
    );
    assert_eq!(
        live_context(&supervisor),
        73_728,
        "disk and live configuration agree"
    );
}
