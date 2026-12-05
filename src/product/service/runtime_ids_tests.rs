//! The rule the service keeps for the engines a catalog defines itself (`service::runtime_ids`): an
//! install or an adoption never writes over such a block, whatever the window does. A default id
//! that is taken gets `<id>-<version>` beside it, and when that is taken too the write is refused
//! and the catalog is left as it was. A second adoption never replaces the first, a refused write of
//! the catalog takes the registration back, and a catalog that does not load is no way round it.
//! Names are synthetic.

use super::configured_tests::{Machine, make_executable, quoted};
use super::*;
use crate::product::types::RuntimeOwnership;
use crate::product::{JobStatus, ProductAction};
use crate::testkit::{PATIENCE, wait_until};
use std::sync::atomic::{AtomicBool, Ordering};

/// An adoption of `program` as `backend`, under `id`, of `version`.
fn adoption(id: &str, backend: &str, version: &str, program: &Path) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.to_owned(),
        backend: backend.to_owned(),
        label: backend.to_owned(),
        version: version.to_owned(),
        program: program.to_path_buf(),
        runtime_dir: None,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn adopt(
    service: &ProductService,
    registration: RuntimeRegistration,
) -> Result<String, ProductError> {
    let job = service
        .inner
        .jobs
        .create("test", service.snapshot().paths.root.join("job.log"));
    let (result, _words) =
        service.run_action(ProductAction::AdoptRuntime { registration }, &job)?;
    Ok(result["runtime"].as_str().unwrap_or_default().to_owned())
}

/// A program that exists and may be run, below `machine`.
fn program(machine: &Machine, relative: &str) -> PathBuf {
    let program = machine.temp.write(relative, "synthetic program");
    make_executable(&program);
    program
}

/// The `[backends.<id>]` table of the catalog file, `None` when there is none.
fn block(machine: &Machine, id: &str) -> Option<toml::Value> {
    let text = std::fs::read_to_string(&machine.paths.catalog).expect("the catalog");
    text.parse::<toml::Table>()
        .expect("the catalog is TOML")
        .get("backends")?
        .get(id)
        .cloned()
}

fn catalog_text(machine: &Machine) -> String {
    std::fs::read_to_string(&machine.paths.catalog).expect("the catalog")
}

fn registered_ids(service: &ProductService) -> Vec<String> {
    service
        .persisted_state()
        .expect("the state file")
        .runtimes
        .into_iter()
        .map(|runtime| runtime.id)
        .collect()
}

#[test]
fn an_adoption_whose_id_is_a_block_of_the_catalog_takes_the_next_id_and_leaves_the_block_alone() {
    let machine = Machine::new("ids-adopt-taken");
    let service = machine.open();
    let owners = block(&machine, "ninfer").expect("the owner's block");
    let elsewhere = program(&machine, "engines/other/ninfer-serve");

    let id = adopt(&service, adoption("ninfer", "ninfer", "0.4.0", &elsewhere))
        .expect("the adoption is written beside the block");

    assert_eq!(id, "ninfer-0.4.0");
    assert_eq!(
        block(&machine, "ninfer"),
        Some(owners),
        "the owner's block is as it was"
    );
    assert!(block(&machine, "ninfer-0.4.0").is_some());
    assert_eq!(registered_ids(&service), ["ninfer-0.4.0"]);
    assert_eq!(
        Machine::runtime(&service, "ninfer").ownership,
        RuntimeOwnership::Configured
    );
    assert_eq!(
        Machine::runtime(&service, "ninfer-0.4.0").ownership,
        RuntimeOwnership::Adopted
    );
}

#[test]
fn an_adoption_is_refused_when_the_next_id_is_a_block_of_the_catalog_too() {
    let machine = Machine::new("ids-adopt-both");
    let blocks = format!(
        "\n[backends.\"ninfer-0.4.0\"]\nkind = \"ninfer\"\nprogram = {}\n",
        quoted(&machine.temp.join("engines/owner/ninfer-serve"))
    );
    let mut text = catalog_text(&machine);
    text.push_str(&blocks);
    std::fs::write(&machine.paths.catalog, &text).expect("the owner's second block");
    let service = machine.open();
    let elsewhere = program(&machine, "engines/other/ninfer-serve");

    let refusal = adopt(&service, adoption("ninfer", "ninfer", "0.4.0", &elsewhere))
        .expect_err("both ids are the owner's");

    assert!(
        matches!(&refusal, ProductError::ConfiguredRuntimeBlock { id } if id == "ninfer-0.4.0"),
        "{refusal}"
    );
    assert!(
        refusal.to_string().contains("ninfer-0.4.0"),
        "it names the block: {refusal}"
    );
    assert_eq!(
        catalog_text(&machine),
        text,
        "the catalog is byte for byte as it was"
    );
    assert!(registered_ids(&service).is_empty());
}

#[test]
fn a_catalog_that_does_not_load_is_no_way_to_write_over_its_engines() {
    let machine = Machine::new("ids-adopt-unloadable");
    machine.write_overlay("bogus = 1\n");
    let service = machine.open();
    let owners = block(&machine, "ninfer").expect("the owner's block");
    let elsewhere = program(&machine, "engines/other/ninfer-serve");

    let id = adopt(&service, adoption("ninfer", "ninfer", "0.4.0", &elsewhere))
        .expect("the adoption goes beside the block, which the catalog file names");

    assert_eq!(id, "ninfer-0.4.0");
    assert_eq!(block(&machine, "ninfer"), Some(owners));
}

#[test]
fn a_second_adoption_never_replaces_the_first() {
    let machine = Machine::new("ids-adopt-twice");
    let service = machine.open();
    let first = program(&machine, "engines/first/vllm");
    let second = program(&machine, "engines/second/vllm");
    adopt(&service, adoption("vllm-unknown", "vllm", "", &first)).expect("the first adoption");

    let refusal = adopt(&service, adoption("vllm-unknown", "vllm", "", &second))
        .expect_err("the id is held for another program");

    assert!(
        matches!(&refusal, ProductError::RuntimeIdTaken { id } if id == "vllm-unknown"),
        "{refusal}"
    );
    let held = service
        .registration_of("vllm-unknown")
        .expect("the state file")
        .expect("the first is still registered");
    // Resolved, and on Windows in the ordinary spelling: an engine handed a `\\?\` path passes it
    // on to tools that cannot read it.
    assert_eq!(
        held.program,
        crate::platform::fs::canonical_path(&first).expect("the first program")
    );
    assert!(!held.program.to_string_lossy().starts_with(r"\\?\"));
    // The same program again is the same adoption: it is taken up, not refused.
    adopt(&service, adoption("vllm-unknown", "vllm", "", &first)).expect("the same program again");
}

/// A validator that accepts until it is told to refuse.
struct Switch(Arc<AtomicBool>);

impl CatalogValidator for Switch {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        if self.0.load(Ordering::SeqCst) {
            Err(Cause::new(std::io::Error::other(
                "refused by the validator",
            )))
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_refused_write_of_the_catalog_takes_the_registration_back() {
    let machine = Machine::new("ids-adopt-refused");
    let refuse = Arc::new(AtomicBool::new(false));
    let service = ProductService::open_with_validator(
        machine.paths.clone(),
        "unused-control-binary".into(),
        Arc::new(Switch(Arc::clone(&refuse))),
    )
    .expect("a service");
    let first = program(&machine, "engines/first/ninfer-serve");
    adopt(&service, adoption("ninfer-mine", "ninfer", "0.1", &first)).expect("the first write");
    let before = catalog_text(&machine);
    refuse.store(true, Ordering::SeqCst);
    let second = program(&machine, "engines/second/ninfer-serve");

    // A new id: nothing of it stays, not for a moment as an engine "from the configuration".
    adopt(&service, adoption("ninfer-new", "ninfer", "0.2", &second))
        .expect_err("the validator refuses the catalog");
    assert_eq!(registered_ids(&service), ["ninfer-mine"]);
    assert!(Machine::runtime_opt(&service, "ninfer-new").is_none());

    // An id that was registered: the registration is what it was.
    adopt(&service, adoption("ninfer-mine", "ninfer", "9.9", &first))
        .expect_err("the validator refuses the catalog");
    let kept = service
        .registration_of("ninfer-mine")
        .expect("the state file")
        .expect("still registered");
    assert_eq!(kept.version, "0.1");
    assert_eq!(catalog_text(&machine), before);
}

#[cfg(unix)]
#[test]
fn two_python_environments_on_one_interpreter_are_both_listed_when_one_is_adopted() {
    let machine = Machine::new("ids-two-venvs");
    let system = machine
        .temp
        .write("system/python3.14", "synthetic interpreter");
    make_executable(&system);
    // The owner's Strata is a venv whose interpreter is a link to the system's.
    let owners = machine.temp.join("engines/strata/.venv/bin/python");
    std::fs::remove_file(&owners).expect("replace the fake interpreter");
    std::os::unix::fs::symlink(&system, &owners).expect("link the interpreter");
    let service = machine.open();
    // Another environment on the same interpreter is adopted.
    machine
        .temp
        .write("engines/poly/.venv/pyvenv.cfg", "home = /usr/bin\n");
    let adopted = machine.temp.join("engines/poly/.venv/bin/python");
    std::fs::create_dir_all(adopted.parent().expect("bin")).expect("bin");
    std::os::unix::fs::symlink(&system, &adopted).expect("link the interpreter");

    let id = adopt(
        &service,
        adoption("polystrata-1.0", "polystrata", "1.0", &adopted),
    )
    .expect("adopted by its own name");

    assert_eq!(id, "polystrata-1.0");
    let ids: Vec<String> = service
        .snapshot()
        .runtimes
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(
        ids,
        ["llama-cpp", "ninfer", "polystrata-1.0", "strata", "vllm"]
    );
    assert_eq!(
        Machine::runtime(&service, "strata").ownership,
        RuntimeOwnership::Configured
    );
    // The interpreter keeps its own name: the folders are resolved, the link is not followed.
    let own_folder = adopted
        .parent()
        .expect("bin")
        .canonicalize()
        .expect("the folder");
    assert_eq!(
        Machine::runtime(&service, "polystrata-1.0").program,
        own_folder.join("python")
    );
}

#[cfg(unix)]
mod install {
    use super::super::multi_archive_tests::{Fixture, Release, names};
    use super::*;

    const OWNERS_BLOCK: &str = "\n[backends.strata]\nkind = \"strata\"\nprogram = \"/synthetic/owner/.venv/bin/python\"\nruntime_dir = \"/synthetic/owner\"\n";

    fn blocks(fixture: &Fixture) -> toml::Table {
        fixture.catalog().parse().expect("the catalog is TOML")
    }

    fn with_blocks(fixture: &Fixture, extra: &str) -> String {
        let mut text = fixture.catalog();
        text.push_str(extra);
        std::fs::write(&fixture.paths.catalog, &text).expect("the owner's blocks");
        text
    }

    /// A program that exists and may be run, below the fixture's own directory.
    fn program_file(fixture: &Fixture, relative: &str) -> PathBuf {
        let path = fixture.tmp.write(relative, "synthetic program");
        make_executable(&path);
        path
    }

    #[test]
    fn an_install_whose_default_id_is_a_block_of_the_catalog_is_written_beside_it() {
        let fixture = Fixture::new();
        with_blocks(&fixture, OWNERS_BLOCK);
        let owners = blocks(&fixture)["backends"]["strata"].clone();
        let release = Release::new("one");

        let (value, _words) = fixture.install(&release.plan("0.2.9")).expect("installed");

        assert_eq!(value["runtime"], "strata-0.2.9");
        let after = blocks(&fixture);
        assert_eq!(
            after["backends"]["strata"], owners,
            "the owner's block is as it was"
        );
        assert!(after["backends"].get("strata-0.2.9").is_some());
        let ids: Vec<String> = fixture.state().runtimes.into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["strata-0.2.9"]);
        assert!(fixture.paths.runtimes.join("strata-0.2.9/0.2.9").is_dir());
        assert!(
            !fixture.paths.runtimes.join("strata").exists(),
            "nothing is installed under the owner's id"
        );
    }

    #[test]
    fn an_install_is_refused_before_it_downloads_when_the_next_id_is_a_block_too() {
        let fixture = Fixture::new();
        let both = format!(
            "{OWNERS_BLOCK}\n[backends.\"strata-0.2.9\"]\nkind = \"strata\"\nprogram = \"/synthetic/owner2/.venv/bin/python\"\n"
        );
        let text = with_blocks(&fixture, &both);
        let release = Release::new("one");

        let refusal = fixture
            .install(&release.plan("0.2.9"))
            .expect_err("both ids are the owner's");

        assert!(
            matches!(&refusal, ProductError::ConfiguredRuntimeBlock { id } if id == "strata-0.2.9"),
            "{refusal}"
        );
        assert_eq!(
            fixture.catalog(),
            text,
            "the catalog is byte for byte as it was"
        );
        assert!(fixture.state().runtimes.is_empty());
        assert!(
            names(&fixture.paths.runtimes).is_empty(),
            "nothing was made on disk"
        );
        assert!(names(&fixture.paths.staging).is_empty());
    }

    #[test]
    fn an_update_of_an_install_made_beside_a_block_is_a_revision_of_it_not_another_registration() {
        let fixture = Fixture::new();
        with_blocks(&fixture, OWNERS_BLOCK);
        let first = Release::new("one");
        fixture
            .install(&first.plan("0.2.8"))
            .expect("the first install");

        let second = Release::new("two");
        let (value, _words) = fixture.install(&second.plan("0.2.9")).expect("the update");

        assert_eq!(
            value["runtime"], "strata-0.2.8",
            "the registration the first install made"
        );
        let registered = fixture.state().runtimes;
        assert_eq!(registered.len(), 1, "no sibling per update: {registered:?}");
        assert_eq!(registered[0].version, "0.2.9");
        assert_eq!(
            registered[0]
                .previous
                .iter()
                .map(|revision| revision.version.as_str())
                .collect::<Vec<_>>(),
            ["0.2.8"],
            "the old version is kept for a roll back"
        );
        assert!(fixture.paths.runtimes.join("strata-0.2.8/0.2.9").is_dir());
        assert!(!fixture.paths.runtimes.join("strata-0.2.9").exists());
        assert_eq!(
            blocks(&fixture)["backends"]["strata"]["program"].as_str(),
            Some("/synthetic/owner/.venv/bin/python"),
            "the owner's block is as it was"
        );
    }

    #[test]
    fn an_install_over_its_own_earlier_install_is_still_an_update() {
        let fixture = Fixture::new();
        let first = Release::new("one");
        fixture
            .install(&first.plan("0.2.8"))
            .expect("the first install");

        let second = Release::new("two");
        let (value, _words) = fixture.install(&second.plan("0.2.9")).expect("the update");

        assert_eq!(
            value["runtime"], "strata",
            "the product's own block keeps its id"
        );
        let ids: Vec<String> = fixture.state().runtimes.into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["strata"]);
    }

    /// A model of the catalog that runs on the registration beside the block.
    const MODEL_ON_BESIDE: &str = "\n[[models]]\nkey = \"demo\"\nfile = \"/synthetic/demo\"\nalias = \"demo\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"strata\"\nbackend_kind = \"strata\"\nbackend_runtime = \"strata-0.2.8\"\nhint = \"demo\"\nargs = [\"-t\", \"2\"]\n\n";

    /// Two managed registrations of one engine and a model on the second. An update that names the
    /// second is a revision of that registration: the first is left as it was, the model keeps its
    /// runtime and now runs the new version. Without a name the plan's own id is installed, so the
    /// first one would have been updated instead and the model would still run the old version.
    #[test]
    fn an_update_names_the_registration_it_updates_and_leaves_the_other_alone() {
        let fixture = Fixture::new();
        with_blocks(&fixture, OWNERS_BLOCK);
        let first = Release::new("one");
        fixture
            .install(&first.plan("0.2.8"))
            .expect("the install beside the block");
        std::fs::write(
            &fixture.paths.catalog,
            fixture.catalog().replace(OWNERS_BLOCK, MODEL_ON_BESIDE),
        )
        .expect("the owner's block is gone, a model is there");
        fixture
            .install(&first.plan("0.2.8"))
            .expect("the install under the engine's own id");

        let second = Release::new("two");
        let (value, _words) = fixture
            .service
            .update_runtime(
                &fixture.service.binding(),
                &second.plan("0.2.9"),
                "strata-0.2.8",
                &fixture.job(),
            )
            .expect("the update of the named runtime");

        assert_eq!(value["runtime"], "strata-0.2.8");
        let registered = fixture.state().runtimes;
        assert_eq!(registered.len(), 2, "no third registration: {registered:?}");
        let named = registered
            .iter()
            .find(|runtime| runtime.id == "strata-0.2.8")
            .expect("the named runtime");
        assert_eq!(named.version, "0.2.9");
        assert_eq!(
            named
                .previous
                .iter()
                .map(|revision| revision.version.as_str())
                .collect::<Vec<_>>(),
            ["0.2.8"],
            "the old version is kept for a roll back"
        );
        let other = registered
            .iter()
            .find(|runtime| runtime.id == "strata")
            .expect("the other runtime");
        assert_eq!(
            other.version, "0.2.8",
            "the other registration is as it was"
        );
        assert!(other.previous.is_empty());
        assert!(fixture.paths.runtimes.join("strata-0.2.8/0.2.9").is_dir());
        assert!(
            !fixture.paths.runtimes.join("strata/0.2.9").exists(),
            "nothing is installed under the other id"
        );
        let after = blocks(&fixture);
        assert!(
            after["backends"]["strata-0.2.8"]["program"]
                .as_str()
                .is_some_and(|program| program.contains("strata-0.2.8/0.2.9")),
            "the named runtime's block names the new version: {:?}",
            after["backends"]["strata-0.2.8"]
        );
        assert!(
            after["backends"]["strata"]["program"]
                .as_str()
                .is_some_and(|program| program.contains("strata/0.2.8")),
            "the other block is as it was: {:?}",
            after["backends"]["strata"]
        );
        let in_use = fixture
            .service
            .remove_runtime(&fixture.service.binding(), "strata-0.2.8", false)
            .expect_err("the model still runs on it");
        assert!(
            matches!(&in_use, ProductError::RuntimeInUse { id, models } if id == "strata-0.2.8" && models == &["demo".to_owned()]),
            "{in_use}"
        );
    }

    /// The action the window sends for an update of a build names that build's registration.
    #[test]
    fn the_action_names_the_runtime_it_updates() {
        let fixture = Fixture::new();
        with_blocks(&fixture, OWNERS_BLOCK);
        let first = Release::new("one");
        fixture
            .install(&first.plan("0.2.8"))
            .expect("the install beside the block");

        let second = Release::new("two");
        let (value, _words) = fixture
            .service
            .run_action(
                ProductAction::InstallRuntime {
                    plan: second.plan("0.2.9"),
                    runtime: Some("strata-0.2.8".to_owned()),
                },
                &fixture.job(),
            )
            .expect("the update of the named runtime");

        assert_eq!(value["runtime"], "strata-0.2.8");
        assert_eq!(fixture.state().runtimes[0].version, "0.2.9");
    }

    /// An update that names a runtime of another engine, one this app did not install, or one no
    /// registration holds is refused before anything is fetched or written.
    #[test]
    fn an_update_of_a_runtime_it_must_not_touch_is_refused_and_changes_nothing() {
        let fixture = Fixture::new();
        let first = Release::new("one");
        fixture.install(&first.plan("0.2.8")).expect("the install");
        let edge0 = program_file(&fixture, "engines/other/edge0-infer");
        adopt(
            &fixture.service,
            adoption("edge0-mine", "edge0", "0.3.2", &edge0),
        )
        .expect("the adoption of another engine");
        let mine = program_file(&fixture, "engines/other/strata");
        adopt(
            &fixture.service,
            adoption("strata-mine", "strata", "0.1.69", &mine),
        )
        .expect("the adoption of the same engine");
        let before = fixture.catalog();
        let second = Release::new("two");
        let update = |id: &str| {
            fixture.service.update_runtime(
                &fixture.service.binding(),
                &second.plan("0.2.9"),
                id,
                &fixture.job(),
            )
        };

        let unknown = update("strata-0.3.0").expect_err("no registration holds that id");
        assert!(
            matches!(&unknown, ProductError::RuntimeNotRegistered { id } if id == "strata-0.3.0"),
            "{unknown}"
        );
        let other_engine = update("edge0-mine").expect_err("another engine");
        assert!(
            matches!(
                &other_engine,
                ProductError::InstallTargetEngine { id, actual, requested }
                    if id == "edge0-mine" && actual == "edge0" && requested == "strata"
            ),
            "{other_engine}"
        );
        let adopted = update("strata-mine").expect_err("not one this app installed");
        assert!(
            matches!(&adopted, ProductError::RuntimeNotManaged),
            "{adopted}"
        );

        assert_eq!(
            fixture.catalog(),
            before,
            "the catalog is byte for byte as it was"
        );
        let mut versions: Vec<(String, String)> = fixture
            .state()
            .runtimes
            .into_iter()
            .map(|runtime| (runtime.id, runtime.version))
            .collect();
        versions.sort();
        assert_eq!(
            versions,
            [
                ("edge0-mine".to_owned(), "0.3.2".to_owned()),
                ("strata".to_owned(), "0.2.8".to_owned()),
                ("strata-mine".to_owned(), "0.1.69".to_owned()),
            ]
        );
        assert_eq!(names(&fixture.paths.runtimes), ["strata"]);
        assert!(names(&fixture.paths.staging).is_empty());
    }
}

#[test]
fn the_pick_of_runtime_ids_uses_the_default_id_when_nothing_is_taken() {
    let machine = Machine::new("ids-free");
    let service = machine.open();
    let elsewhere = program(&machine, "engines/other/freetoken-python");

    // `freetoken` is no block of this catalog: the id is the one that was asked.
    let id = adopt(
        &service,
        adoption("freetoken", "freetoken", "0.4.1", &elsewhere),
    );

    assert_eq!(id.expect("adopted"), "freetoken");
}

#[test]
fn a_registration_whose_block_is_already_gone_is_removed_all_the_same() {
    let machine = Machine::new("ids-remove-orphan");
    let service = machine.open();
    let elsewhere = program(&machine, "engines/other/ninfer-serve");
    adopt(
        &service,
        adoption("ninfer-mine", "ninfer", "0.1", &elsewhere),
    )
    .expect("adopted");
    // A crash between the two writes of an adoption leaves a registration with no block, or the
    // owner takes the block out by hand: the catalog has none of it any more.
    let text = catalog_text(&machine);
    let mut root: toml::Table = text.parse().expect("the catalog is TOML");
    root["backends"]
        .as_table_mut()
        .expect("backends")
        .remove("ninfer-mine");
    std::fs::write(
        &machine.paths.catalog,
        toml::to_string_pretty(&root).expect("TOML"),
    )
    .expect("edit");
    let service = machine.open();
    let id = service
        .dispatch(ProductAction::RemoveRuntime {
            id: "ninfer-mine".into(),
            delete_files: false,
        })
        .expect("queued");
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
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert!(registered_ids(&service).is_empty());
    assert!(Machine::runtime_opt(&service, "ninfer-mine").is_none());
}

#[test]
fn a_catalog_that_cannot_be_read_again_is_in_the_facts_until_it_can() {
    let machine = Machine::new("ids-reread-error");
    let service = machine.open();
    assert_eq!(
        service.engine_facts().expect("facts").configuration_error,
        None
    );
    let good = catalog_text(&machine);
    std::fs::write(&machine.paths.catalog, "[backends\n").expect("break the catalog");

    service
        .reread_catalog()
        .expect_err("the catalog is not TOML");

    let said = service.engine_facts().expect("facts").configuration_error;
    assert!(said.is_some(), "the shell can say it once");
    assert_eq!(
        service.snapshot().runtimes.len(),
        4,
        "the snapshot is as it was"
    );
    std::fs::write(&machine.paths.catalog, good).expect("mend the catalog");
    service.reread_catalog().expect("read again");
    assert_eq!(
        service.engine_facts().expect("facts").configuration_error,
        None
    );
}
