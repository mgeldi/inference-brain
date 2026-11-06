//! The service's own "Start at login" writer goes to the directory the service was given. The
//! session's directory is the person's `~/.config/autostart`: a test process is never given it
//! (`platform::paths::session_autostart_dir`), so a service that was not given a directory fails
//! the toggle with `NoAutostartDirectory` instead of writing an entry the next login would obey.

use super::*;
use crate::product::{ProductAction, ProductPaths};
use crate::testkit::TempDir;

const ENTRY: &str = crate::app::autostart::ENTRY_NAME;

fn service(temp: &TempDir) -> ProductService {
    ProductService::open(
        ProductPaths::from_root(temp.join("app")),
        "unused-control-binary".into(),
    )
    .expect("a service")
}

fn toggle(service: &ProductService, temp: &TempDir, enabled: bool) -> super::actions::ActionResult {
    let job = service.inner.jobs.create("test", temp.join("app/job.log"));
    service.run_action(ProductAction::SetAutostart { enabled }, &job)
}

#[test]
fn the_toggle_writes_and_removes_the_entry_in_the_directory_the_service_was_given() {
    let temp = TempDir::new("service-autostart");
    let entries = temp.join("autostart");
    let service = service(&temp).with_autostart_dir(entries.clone());

    toggle(&service, &temp, true).expect("turn it on");
    let entry = std::fs::read_to_string(entries.join(ENTRY)).expect("the entry");
    let program = std::env::current_exe().expect("this test binary");
    assert!(
        entry.contains(&format!("Exec={} --autostart", program.display())),
        "the entry names this executable with the flag: {entry}"
    );
    assert!(
        entry
            .lines()
            .any(|line| line == "X-Inference-Brain-Managed=true"),
        "and carries the mark that makes it the product's: {entry}"
    );
    assert!(service.snapshot().autostart_enabled);

    toggle(&service, &temp, false).expect("turn it off");
    assert!(!entries.join(ENTRY).exists(), "the entry is taken away");
    assert!(!service.snapshot().autostart_enabled);
}

#[test]
fn a_service_with_no_directory_of_its_own_is_refused_the_sessions_and_writes_nothing() {
    let temp = TempDir::new("service-autostart-guard");
    let service = service(&temp);

    let refused = toggle(&service, &temp, true);

    assert!(
        matches!(refused, Err(ProductError::NoAutostartDirectory)),
        "{refused:?}"
    );
    assert!(
        !service.snapshot().autostart_enabled,
        "a refused toggle changes nothing"
    );
}

#[test]
fn a_file_the_product_did_not_make_is_neither_replaced_nor_removed() {
    let temp = TempDir::new("service-autostart-foreign");
    let entries = temp.join("autostart");
    let theirs = "[Desktop Entry]\nName=Mine\nExec=env X=1 ib app\n";
    temp.write(format!("autostart/{ENTRY}"), theirs);
    let service = service(&temp).with_autostart_dir(entries.clone());

    let refused = toggle(&service, &temp, true);
    assert!(
        matches!(refused, Err(ProductError::Autostart(_))),
        "{refused:?}"
    );
    toggle(&service, &temp, false).expect("off leaves it");

    assert_eq!(
        std::fs::read_to_string(entries.join(ENTRY)).expect("their file"),
        theirs
    );
}
