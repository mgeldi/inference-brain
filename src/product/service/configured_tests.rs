//! A catalog whose engines are `[backends.*]` blocks, some of them set by the machine overlay, and
//! no state file: nothing was installed or adopted through the product, yet the engines are there
//! and models run on them. The snapshot and the Engines facts count them as installed engines
//! ("from the configuration"), read their versions from their files, name a program that is gone
//! with its path, and leave its files alone: a removal is refused while a model runs on the engine
//! and the catalog stays untouched then (the removal of an unused block is `remove_configured_tests`).
//! Names are synthetic.

use super::*;
use crate::backend_kind::BackendKind;
use crate::product::engine_facts::{BuildHealth, RepairCode};
use crate::product::recipes::tested_version;
use crate::product::types::{ProductPlatform, RuntimeOwnership};
use crate::product::{JobStatus, ProductAction, ProductPaths};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::path::PathBuf;

/// A machine with four engines: three set by the overlay to programs that exist, one only in the
/// catalog with a program that is not there.
pub(super) struct Machine {
    pub(super) temp: TempDir,
    pub(super) paths: ProductPaths,
}

pub(super) fn quoted(path: &std::path::Path) -> String {
    format!("{:?}", path.display().to_string())
}

pub(super) fn make_executable(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .expect("make the fake program executable");
    }
    #[cfg(not(unix))]
    let _ = path; // best effort: a file counts as runnable by its extension on this platform
}

impl Machine {
    /// The pin of llama.cpp for this system, as a build number.
    pub(super) fn pinned_build() -> String {
        tested_version(BackendKind::LlamaCpp, &ProductPlatform::current())
            .expect("llama.cpp has a pin on the systems the product installs it on")
            .to_owned()
    }

    pub(super) fn new(label: &str) -> Self {
        let temp = TempDir::new(label);
        let paths = ProductPaths::from_root(temp.join("app"));
        let pin = Self::pinned_build();
        let number = pin.trim_start_matches('b');
        for program in [
            "engines/llama/build/bin/llama-server",
            "engines/ninfer/build/bin/ninfer-serve",
            "engines/strata/.venv/bin/python",
        ] {
            make_executable(&temp.write(program, "synthetic program"));
        }
        temp.write(
            "engines/llama/build/common/build-info.cpp",
            format!("int LLAMA_BUILD_NUMBER = {number};\n"),
        );
        temp.write(
            "engines/ninfer/CMakeLists.txt",
            "project(ninfer VERSION 0.3.1 LANGUAGES CXX)\n",
        );
        temp.write("engines/strata/.venv/pyvenv.cfg", "home = /usr/bin\n");
        temp.write(
            "engines/strata/engine/BUILD.json",
            r#"{"version": "0.1.44"}"#,
        );
        temp.write(format!("app/{CATALOG}"), Self::catalog(&temp));
        temp.write("app/inference-brain.local.toml", Self::overlay(&temp));
        Self { temp, paths }
    }

    pub(super) fn catalog(temp: &TempDir) -> String {
        let mut text = format!(
            r#"
[settings]
default_model = "alpha"
fallback_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = {models}
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "runtimes/llama-cpp/bin/llama-server"

[backends.ninfer]
kind = "ninfer"
program = "runtimes/ninfer/bin/ninfer-serve"

[backends.strata]
kind = "strata"
program = "runtimes/strata/.venv/bin/python"

[backends.vllm]
kind = "vllm"
program = "runtimes/vllm/bin/vllm"
"#,
            models = quoted(&temp.join("models")),
        );
        for (key, backend) in [
            ("alpha", "llama-cpp"),
            ("beta", "llama-cpp"),
            ("gamma", "ninfer"),
        ] {
            text.push_str(&format!(
                r#"
[[models]]
key = "{key}"
file = "{key}.gguf"
alias = "{key}"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "{backend}"
backend_kind = "{backend}"
hint = "test"
args = []
"#
            ));
        }
        text
    }

    fn overlay(temp: &TempDir) -> String {
        format!(
            r#"
[backends.llama-cpp]
program = {llama}
runtime_dir = {llama_dir}

[backends.ninfer]
program = {ninfer}

[backends.strata]
program = {strata}
runtime_dir = {strata_dir}
"#,
            llama = quoted(&temp.join("engines/llama/build/bin/llama-server")),
            llama_dir = quoted(&temp.join("engines/llama/build/bin")),
            ninfer = quoted(&temp.join("engines/ninfer/build/bin/ninfer-serve")),
            strata = quoted(&temp.join("engines/strata/.venv/bin/python")),
            strata_dir = quoted(&temp.join("engines/strata")),
        )
    }

    pub(super) fn write_overlay(&self, text: &str) {
        std::fs::write(
            self.paths
                .catalog
                .with_file_name("inference-brain.local.toml"),
            text,
        )
        .expect("write the overlay");
    }

    pub(super) fn open(&self) -> ProductService {
        ProductService::open(self.paths.clone(), "unused-control-binary".into()).expect("a service")
    }

    /// The registered runtime `id`, from the snapshot, when there is one.
    pub(super) fn runtime_opt(service: &ProductService, id: &str) -> Option<RuntimeRegistration> {
        service
            .snapshot()
            .runtimes
            .into_iter()
            .find(|runtime| runtime.id == id)
    }

    /// The registered runtime `id`, from the snapshot.
    pub(super) fn runtime(service: &ProductService, id: &str) -> RuntimeRegistration {
        service
            .snapshot()
            .runtimes
            .into_iter()
            .find(|runtime| runtime.id == id)
            .unwrap_or_else(|| panic!("`{id}` is registered"))
    }
}

pub(super) const CATALOG: &str = "inference-brain.models.toml";

#[test]
fn the_engines_of_the_catalog_and_the_overlay_are_installed_engines_with_no_state_file() {
    let machine = Machine::new("configured-snapshot");
    assert!(
        !machine.paths.state.exists(),
        "nothing was installed or adopted through the product"
    );
    let service = machine.open();

    let snapshot = service.snapshot();

    let ids: Vec<&str> = snapshot.runtimes.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["llama-cpp", "ninfer", "strata", "vllm"]);
    assert!(
        snapshot
            .runtimes
            .iter()
            .all(|runtime| runtime.ownership == RuntimeOwnership::Configured),
        "none is the product's own"
    );
    let llama = Machine::runtime(&service, "llama-cpp");
    assert_eq!(llama.backend, "llama-cpp");
    assert_eq!(
        llama.program,
        machine.temp.join("engines/llama/build/bin/llama-server"),
        "the overlay's program, not the catalog's placeholder"
    );
    assert_eq!(llama.version, Machine::pinned_build());
    assert_eq!(Machine::runtime(&service, "ninfer").version, "0.3.1");
    assert_eq!(Machine::runtime(&service, "strata").version, "0.1.44");
    assert_eq!(
        Machine::runtime(&service, "vllm").version,
        "",
        "no file states it: the window says the version is unknown"
    );
}

#[test]
fn the_models_of_such_a_catalog_run_on_registered_engines() {
    let machine = Machine::new("configured-models");
    let service = machine.open();
    let snapshot = service.snapshot();

    assert_eq!(snapshot.catalog.models.len(), 3);
    for model in &snapshot.catalog.models {
        assert!(
            snapshot
                .runtimes
                .iter()
                .any(|runtime| runtime.id == model.runtime_id),
            "{} runs on `{}`, which is registered",
            model.key,
            model.runtime_id
        );
    }
}

#[test]
fn the_facts_call_a_configured_build_by_its_own_version_and_a_missing_program_by_its_path() {
    let machine = Machine::new("configured-facts");
    let service = machine.open();

    let facts = service.engine_facts().expect("facts");

    assert_eq!(facts.builds.len(), 4);
    let fact = |id: &str| {
        facts
            .builds
            .iter()
            .find(|build| build.runtime_id == id)
            .unwrap_or_else(|| panic!("a fact for `{id}`"))
    };
    for id in ["llama-cpp", "ninfer", "strata"] {
        assert_eq!(fact(id).health, BuildHealth::Ok, "{id}");
    }
    // Whether it is the version this release tried is the window's comparison of the two: the
    // build's own version (the registration) against the one the facts name as tried.
    let llama = Machine::runtime(&service, "llama-cpp");
    assert_eq!(
        fact("llama-cpp").pinned_version.as_deref(),
        Some(llama.version.as_str()),
        "the build's own version is the tested one"
    );
    let BuildHealth::Broken { code, subject } = &fact("vllm").health else {
        panic!("a program that is not there is broken");
    };
    assert_eq!(*code, RepairCode::ProgramMissing);
    assert!(
        PathBuf::from(subject).ends_with("runtimes/vllm/bin/vllm"),
        "the path is named: {subject}"
    );
}

/// A registration of the state file for `backend`.
fn registered(
    id: &str,
    backend: &str,
    program: PathBuf,
    runtime_dir: Option<PathBuf>,
) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.to_owned(),
        backend: backend.to_owned(),
        label: id.to_owned(),
        version: "1.0".to_owned(),
        program,
        runtime_dir,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

#[test]
fn a_registration_of_the_state_file_wins_over_the_block_it_wrote_and_nothing_shows_twice() {
    let machine = Machine::new("configured-merge");
    let service = machine.open();
    let program = machine.temp.join("engines/llama/build/bin/llama-server");
    // The block of an adoption has the id of the registration: the registration is the one shown.
    service
        .upsert_registration(registered("llama-cpp", "llama-cpp", program, None))
        .expect("a registration is kept");
    // The same engine under another name: the same kind, program and runtime directory as written.
    let checkout = machine.temp.join("engines/strata");
    let interpreter = machine.temp.join("engines/strata/.venv/bin/python");
    service
        .upsert_registration(registered(
            "strata-copy",
            "strata",
            interpreter,
            Some(checkout),
        ))
        .expect("a registration is kept");

    let runtimes = service.snapshot().runtimes;

    let ids: Vec<&str> = runtimes.iter().map(|runtime| runtime.id.as_str()).collect();
    assert_eq!(ids, ["llama-cpp", "ninfer", "strata-copy", "vllm"]);
    assert_eq!(
        Machine::runtime(&service, "llama-cpp").ownership,
        RuntimeOwnership::Adopted
    );
    assert_eq!(
        Machine::runtime(&service, "ninfer").ownership,
        RuntimeOwnership::Configured
    );
    assert_eq!(
        machine.open().snapshot().runtimes.len(),
        4,
        "the same after a reopen"
    );
}

#[test]
fn removing_a_configured_engine_is_refused_and_the_catalog_is_left_as_it_is() {
    let machine = Machine::new("configured-remove");
    let service = machine.open();
    let before = std::fs::read_to_string(&machine.paths.catalog).expect("the catalog");

    let id = service
        .dispatch(ProductAction::RemoveRuntime {
            id: "ninfer".into(),
            delete_files: false,
        })
        .expect("the job is queued");
    let mut ended = None;
    wait_until("the job ends", PATIENCE, || {
        ended = service
            .snapshot()
            .jobs
            .into_iter()
            .find(|job| job.id == id)
            .filter(|job| !matches!(job.status, JobStatus::Queued | JobStatus::Running));
        ended.is_some()
    });

    let job = ended.expect("the job ended");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    assert!(
        service
            .snapshot()
            .runtimes
            .iter()
            .any(|runtime| runtime.id == "ninfer"),
        "it is still registered"
    );
    assert_eq!(
        std::fs::read_to_string(&machine.paths.catalog).expect("the catalog"),
        before,
        "the owner's block is untouched"
    );
}

#[test]
fn a_catalog_without_an_overlay_still_names_its_engines() {
    let machine = Machine::new("configured-no-overlay");
    std::fs::remove_file(
        machine
            .paths
            .catalog
            .with_file_name("inference-brain.local.toml"),
    )
    .expect("remove the overlay");
    let service = machine.open();

    let llama = Machine::runtime(&service, "llama-cpp");

    assert!(
        llama
            .program
            .ends_with("runtimes/llama-cpp/bin/llama-server"),
        "the catalog's own program: {}",
        llama.program.display()
    );
    assert_eq!(llama.ownership, RuntimeOwnership::Configured);
}

#[test]
fn a_catalog_that_does_not_load_still_names_the_engines_its_own_file_defines() {
    let machine = Machine::new("configured-broken");
    // The overlay has a key the loader refuses: the daemon would not start on this pair.
    machine.write_overlay("bogus = 1\n");

    let service = machine.open();

    // Never a silent empty list: the engines are the ones the catalog file names (without the
    // overlay's say-so), and the facts say why, for the logs.
    let ids: Vec<String> = service
        .snapshot()
        .runtimes
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, ["llama-cpp", "ninfer", "strata", "vllm"]);
    assert!(
        Machine::runtime(&service, "llama-cpp")
            .program
            .ends_with("runtimes/llama-cpp/bin/llama-server"),
        "the catalog's own program, not the overlay's"
    );
    assert_eq!(
        service.snapshot().catalog.models.len(),
        3,
        "the catalog is still shown"
    );
    let facts = service.engine_facts().expect("facts");
    assert!(facts.configuration_error.is_some());
    assert_eq!(facts.builds.len(), 4);
}

#[test]
fn a_catalog_that_loads_has_no_configuration_error() {
    let machine = Machine::new("configured-loads");

    let facts = machine.open().engine_facts().expect("facts");

    assert_eq!(facts.configuration_error, None);
}

#[test]
fn the_overlay_the_daemon_names_is_the_one_that_is_read() {
    let machine = Machine::new("configured-daemon-overlay");
    let service = machine.open();
    let program = machine
        .temp
        .write("engines/named/ninfer-serve", "synthetic program");
    make_executable(&program);
    // The overlay of this process's own environment (beside the catalog) says one thing, the one
    // the daemon loaded says another.
    let named = machine.temp.write(
        "elsewhere/overlay.toml",
        format!("[backends.ninfer]\nprogram = {}\n", quoted(&program)),
    );
    let mut binding = service.binding();
    binding.local_config = Some(named);

    service.bind(binding);

    assert_eq!(Machine::runtime(&service, "ninfer").program, program);
}

#[test]
fn rereading_the_catalog_takes_up_a_hand_edit_of_the_overlay() {
    let machine = Machine::new("configured-reread");
    let service = machine.open();
    let moved = machine
        .temp
        .write("engines/ninfer-next/bin/ninfer-serve", "synthetic");
    make_executable(&moved);
    machine.write_overlay(&format!(
        "[backends.ninfer]\nprogram = {}\n",
        quoted(&moved)
    ));
    assert_ne!(
        Machine::runtime(&service, "ninfer").program,
        moved,
        "premise: the snapshot is stale"
    );

    service.reread_catalog().expect("the files are read again");

    assert_eq!(Machine::runtime(&service, "ninfer").program, moved);
}

#[test]
fn a_service_moved_to_the_catalog_of_the_daemon_shows_its_engines() {
    let machine = Machine::new("configured-bind");
    let other = TempDir::new("configured-bind-other");
    let paths = ProductPaths::from_root(other.join("app"));
    let service = ProductService::open_existing(paths, "unused-control-binary".into())
        .expect("a service on a catalog that is not there");
    assert!(service.snapshot().runtimes.is_empty());

    service.bind(CatalogBinding::of(&machine.paths.catalog));

    let ids: Vec<String> = service
        .snapshot()
        .runtimes
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, ["llama-cpp", "ninfer", "strata", "vllm"]);
}

#[test]
fn a_refresh_reads_the_overlay_again() {
    let machine = Machine::new("configured-refresh");
    let service = machine.open();
    let moved = machine
        .temp
        .write("engines/ninfer-next/bin/ninfer-serve", "synthetic");
    make_executable(&moved);
    machine.write_overlay(&format!(
        "[backends.ninfer]\nprogram = {}\n",
        quoted(&moved)
    ));

    service.refresh_snapshot().expect("a refresh");

    assert_eq!(Machine::runtime(&service, "ninfer").program, moved);
}

#[test]
fn the_pick_of_a_model_runtime_is_a_configured_engine_too() {
    let machine = Machine::new("configured-require");
    let service = machine.open();

    assert!(service.require_runtime("ninfer").is_ok());
    assert!(service.require_runtime("no-such-engine").is_err());
}

#[test]
fn an_engine_whose_version_nobody_found_is_adopted_with_the_version_unknown() {
    let machine = Machine::new("configured-adopt-unknown");
    let service = machine.open();
    let program = machine
        .temp
        .write("engines/other/bin/ninfer-serve", "synthetic program");
    make_executable(&program);
    let job = service
        .inner
        .jobs
        .create("test", machine.paths.root.join("job.log"));

    service
        .run_action(
            ProductAction::AdoptRuntime {
                registration: RuntimeRegistration {
                    id: "ninfer-unknown".to_owned(),
                    backend: "ninfer".to_owned(),
                    label: "NInfer".to_owned(),
                    version: String::new(),
                    program,
                    runtime_dir: None,
                    ownership: RuntimeOwnership::Adopted,
                    source: None,
                    integrity: None,
                    previous: Vec::new(),
                },
            },
            &job,
        )
        .expect("a version that is not known is no reason to refuse");

    let adopted = Machine::runtime(&service, "ninfer-unknown");
    assert_eq!(adopted.version, "");
    assert_eq!(adopted.ownership, RuntimeOwnership::Adopted);
    let state: PersistedState =
        storage::read_json_or(&machine.paths.state).expect("the state file");
    assert_eq!(
        state.runtimes.len(),
        1,
        "only the adoption is in the state file"
    );
}
