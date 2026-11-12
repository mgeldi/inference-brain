//! The same program of an engine is registered once: asked for under a second name, the adoption
//! answers with the engine that is there and adds nothing.

use super::actions::ActionResult;
use super::*;
use crate::product::types::RuntimeOwnership;
use crate::product::{ProductAction, ProductPaths};
use crate::testkit::TempDir;

fn run(service: &ProductService, action: ProductAction) -> ActionResult {
    let job = service
        .inner
        .jobs
        .create("test", service.snapshot().paths.root.join("job.log"));
    service.run_action(action, &job)
}

fn adopted(id: &str, program: &std::path::Path) -> ProductAction {
    ProductAction::AdoptRuntime {
        registration: RuntimeRegistration {
            id: id.to_owned(),
            backend: "llama-cpp".to_owned(),
            label: "llama.cpp".to_owned(),
            version: "b1".to_owned(),
            program: program.to_path_buf(),
            runtime_dir: None,
            ownership: RuntimeOwnership::Adopted,
            source: None,
            integrity: None,
            previous: Vec::new(),
        },
    }
}

#[test]
fn a_program_adopted_already_is_not_registered_a_second_time() {
    let temp = TempDir::new("adopt-twice");
    let paths = ProductPaths::from_root(temp.join("app"));
    let service = ProductService::open(paths, "unused-control-binary".into()).expect("a service");
    let program = temp.write("engines/llama/llama-server.exe", "not run");

    let (first, _) = run(&service, adopted("llama-b1", &program)).expect("the first adoption");
    assert_eq!(first["runtime"], "llama-b1");
    let (second, words) = run(&service, adopted("llama-b1-b1", &program)).expect("the second ask");

    assert_eq!(second["runtime"], "llama-b1", "the engine that is there");
    assert_eq!(words, "The engine is registered already; nothing was added");
    let ids: Vec<String> = service
        .persisted_state()
        .expect("the state")
        .runtimes
        .into_iter()
        .map(|runtime| runtime.id)
        .collect();
    assert_eq!(ids, ["llama-b1"]);
}
