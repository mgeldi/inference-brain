//! What path an adopted program is registered under: the folders it is in are resolved, its own
//! name is kept. The interpreter of a Python environment is a link to the system's, and the
//! registration has to name the link, or the engine would start without its environment.

use super::*;
use crate::backend_kind::BackendKind;
use crate::product::types::RuntimeOwnership;
use crate::product::{ProductAction, ProductPaths};
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::os::unix::fs::symlink;

/// A service on a fresh data root with no runtime registered.
fn service_in(temp: &TempDir) -> ProductService {
    let paths = ProductPaths::from_root(temp.join("app"));
    storage::ensure_private_layout(&paths).expect("the layout");
    ProductService::open(paths, "unused-control-binary".into()).expect("a service")
}

fn registration(backend: BackendKind, program: PathBuf) -> RuntimeRegistration {
    RuntimeRegistration {
        id: format!("{}-1.0", backend.as_str()),
        backend: backend.as_str().to_owned(),
        label: backend.as_str().to_owned(),
        version: "1.0".to_owned(),
        program,
        runtime_dir: None,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn adopt(service: &ProductService, registration: RuntimeRegistration) -> RuntimeRegistration {
    let id = registration.id.clone();
    let job = service
        .inner
        .jobs
        .create("test", service.snapshot().paths.root.join("job.log"));
    service
        .run_action(ProductAction::AdoptRuntime { registration }, &job)
        .expect("adopt the runtime");
    let state: PersistedState =
        storage::read_json_or(&service.snapshot().paths.state).expect("the state file");
    state
        .runtimes
        .into_iter()
        .find(|runtime| runtime.id == id)
        .expect("the runtime is registered")
}

#[test]
fn the_interpreter_of_an_environment_is_registered_by_its_own_name_not_the_systems() {
    let temp = TempDir::new("adopt-venv");
    let system = temp.join("system/python3");
    write_fake_server(&system, "#!/bin/sh\nexit 0\n");
    temp.write("checkout/.venv/pyvenv.cfg", "home = /usr/bin\n");
    std::fs::create_dir_all(temp.join("checkout/.venv/bin")).expect("create bin");
    symlink(&system, temp.join("checkout/.venv/bin/python")).expect("link the interpreter");
    let service = service_in(&temp);

    let adopted = adopt(
        &service,
        registration(BackendKind::Strata, temp.join("checkout/.venv/bin/python")),
    );

    let checkout = std::fs::canonicalize(temp.join("checkout")).expect("the checkout is there");
    assert_eq!(
        adopted.program,
        checkout.join(".venv/bin/python"),
        "the environment's link stays; the system interpreter it leads to is not registered"
    );
    assert_ne!(
        adopted.program,
        std::fs::canonicalize(&system).expect("the system's")
    );
}

#[test]
fn a_native_program_is_registered_by_its_target_so_that_what_sits_beside_it_is_found() {
    let temp = TempDir::new("adopt-native-link");
    write_fake_server(&temp.join("build/bin/llama-server"), "#!/bin/sh\nexit 0\n");
    temp.write("build/bin/libllama.so", "the build's own library");
    std::fs::create_dir_all(temp.join("usr/bin")).expect("create bin");
    symlink(
        temp.join("build/bin/llama-server"),
        temp.join("usr/bin/llama-server"),
    )
    .expect("link the program");
    let service = service_in(&temp);

    let adopted = adopt(
        &service,
        registration(BackendKind::LlamaCpp, temp.join("usr/bin/llama-server")),
    );

    let build = std::fs::canonicalize(temp.join("build/bin")).expect("the build is there");
    assert_eq!(
        adopted.program,
        build.join("llama-server"),
        "the link is followed to the build's own folder"
    );
    assert!(
        adopted
            .program
            .parent()
            .is_some_and(|folder| folder.join("libllama.so").is_file())
    );
}

#[test]
fn the_decision_is_the_adapters_not_the_file_names() {
    // A native engine's program that is named `python` is still resolved to its target, and an
    // environment engine's interpreter keeps its link whatever it is called.
    let temp = TempDir::new("adopt-by-hosting");
    write_fake_server(&temp.join("real/python"), "#!/bin/sh\nexit 0\n");
    temp.write("env/.venv/pyvenv.cfg", "home = /usr/bin\n");
    std::fs::create_dir_all(temp.join("env/.venv/bin")).expect("create bin");
    symlink(temp.join("real/python"), temp.join("env/.venv/bin/python")).expect("link");
    std::fs::create_dir_all(temp.join("native")).expect("create folder");
    symlink(temp.join("real/python"), temp.join("native/python")).expect("link");
    let service = service_in(&temp);

    let native = adopt(
        &service,
        registration(BackendKind::NInfer, temp.join("native/python")),
    );
    let real = std::fs::canonicalize(temp.join("real")).expect("the folder is there");
    assert_eq!(native.program, real.join("python"));

    let hosted = adopt(
        &service,
        registration(BackendKind::PolyStrata, temp.join("env/.venv/bin/python")),
    );
    let env = std::fs::canonicalize(temp.join("env")).expect("the folder is there");
    assert_eq!(hosted.program, env.join(".venv/bin/python"));
}

#[test]
fn the_folders_of_a_program_are_resolved_and_dot_parts_are_gone() {
    let temp = TempDir::new("adopt-folders");
    write_fake_server(&temp.join("real/bin/llama-server"), "#!/bin/sh\nexit 0\n");
    symlink(temp.join("real"), temp.join("alias")).expect("link the folder");
    let service = service_in(&temp);

    let adopted = adopt(
        &service,
        registration(
            BackendKind::LlamaCpp,
            temp.join("alias/bin/../bin/llama-server"),
        ),
    );

    let real = std::fs::canonicalize(temp.join("real")).expect("the folder is there");
    assert_eq!(adopted.program, real.join("bin/llama-server"));
}
