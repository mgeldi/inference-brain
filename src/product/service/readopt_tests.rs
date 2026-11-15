//! An engine that is registered is never made another kind of engine by the setup (T-09Z3 c): the
//! one-button setup writes the block of a recorded runtime into a catalog that lacks it by asking
//! for the registration again, exactly as the state file holds it, and that keeps what the
//! registration is. A managed install stays managed, with its rollback and the removal of its
//! files; an adoption of the same program under another ownership (the Engines screen's) is still
//! the person's own word and still makes it adopted.

use super::actions::ActionResult;
use super::*;
use crate::product::types::RuntimeOwnership;
use crate::product::{ProductAction, ProductPaths};
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;

fn service_in(temp: &TempDir) -> ProductService {
    let paths = ProductPaths::from_root(temp.join("app"));
    storage::ensure_private_layout(&paths).expect("the layout");
    ProductService::open(paths, "unused-control-binary".into()).expect("a service")
}

/// A managed install of llama.cpp as the product writes it: below its runtimes folder, with a kept
/// revision, registered in the state file and, as `install_runtime` leaves it, not yet in a catalog
/// that was made after.
fn managed(service: &ProductService) -> RuntimeRegistration {
    let root = service.snapshot().paths.runtimes;
    let (now, before) = (root.join("llama-cpp/b2"), root.join("llama-cpp/b1"));
    let program = now.join("llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    write_fake_server(&before.join("llama-server"), "#!/bin/sh\nexit 0\n");
    let registration = RuntimeRegistration {
        id: "llama-cpp".to_owned(),
        backend: "llama-cpp".to_owned(),
        label: "llama.cpp".to_owned(),
        version: "b2".to_owned(),
        program,
        runtime_dir: Some(now),
        ownership: RuntimeOwnership::Managed,
        source: Some("archive:llama-cpp/b2".to_owned()),
        integrity: Some(format!("sha256:{}", "0".repeat(64))),
        previous: vec![crate::product::types::RuntimeRevision {
            version: "b1".to_owned(),
            program: before.join("llama-server"),
            runtime_dir: Some(before),
            source: Some("archive:llama-cpp/b1".to_owned()),
            integrity: None,
            label: None,
        }],
    };
    service
        .upsert_registration(registration.clone())
        .expect("the registration is written");
    registration
}

fn run(service: &ProductService, action: ProductAction) -> ActionResult {
    let job = service
        .inner
        .jobs
        .create("test", service.snapshot().paths.root.join("job.log"));
    service.run_action(action, &job)
}

fn held(service: &ProductService) -> RuntimeRegistration {
    service
        .registration_of("llama-cpp")
        .expect("the state is readable")
        .expect("the runtime is registered")
}

#[test]
fn asking_for_a_registration_again_exactly_as_held_keeps_a_managed_install_managed() {
    let temp = TempDir::new("readopt-managed");
    let service = service_in(&temp);
    let registration = managed(&service);

    run(
        &service,
        ProductAction::AdoptRuntime {
            registration: registration.clone(),
        },
    )
    .expect("the block is written");

    let after = held(&service);
    assert_eq!(after.ownership, RuntimeOwnership::Managed);
    assert_eq!(after.source, registration.source);
    assert_eq!(after.integrity, registration.integrity);
    assert_eq!(after.previous.len(), 1, "the kept revision is still there");
    let catalog = std::fs::read_to_string(service.snapshot().paths.catalog).expect("the catalog");
    assert!(
        catalog.contains("[backends.llama-cpp]") || catalog.contains("backends.llama-cpp"),
        "the block of the engine is in the catalog now: {catalog}"
    );
    // the files of a managed install can still be removed with it, which an adopted one forbids
    let removed = run(
        &service,
        ProductAction::RemoveRuntime {
            id: "llama-cpp".to_owned(),
            delete_files: true,
        },
    );
    assert!(removed.is_ok(), "{removed:?}");
    assert!(
        !registration.program.exists(),
        "the files went with the registration"
    );
}

#[test]
fn the_same_program_adopted_as_the_persons_own_is_still_adopted() {
    let temp = TempDir::new("readopt-flip");
    let service = service_in(&temp);
    let registration = managed(&service);

    run(
        &service,
        ProductAction::AdoptRuntime {
            registration: RuntimeRegistration {
                ownership: RuntimeOwnership::Adopted,
                source: None,
                previous: Vec::new(),
                ..registration
            },
        },
    )
    .expect("the adoption");

    assert_eq!(held(&service).ownership, RuntimeOwnership::Adopted);
    let removed = run(
        &service,
        ProductAction::RemoveRuntime {
            id: "llama-cpp".to_owned(),
            delete_files: true,
        },
    );
    assert!(
        removed.is_err(),
        "an adopted engine's files are the person's"
    );
}
