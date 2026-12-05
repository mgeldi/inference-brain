//! `ProductService` end to end on a temporary data root: installs (with a bash script standing
//! in for the Python interpreter), cancellation, catalog validation, exports and snapshot
//! refresh. No network, no real backend, no supervisor except the one-endpoint fake below.

use super::*;
#[cfg(unix)]
use crate::product::RuntimeOwnership;
use crate::product::jobs::JobHandle;
use crate::product::{
    ArchiveFormat, InstallPlan, InstallSource, ModelDraft, ProductPaths, ProductPlatform,
};
use crate::testkit::TempDir;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

struct Fixture {
    tmp: TempDir,
    paths: ProductPaths,
    service: ProductService,
}

impl Fixture {
    fn new() -> Self {
        Self::with_validator(Arc::new(AcceptAll))
    }

    /// A service whose catalog changes are checked by the real `ib doctor` logic, on a daemon in
    /// a place of the test's own.
    fn validating() -> Self {
        Self::with_validator(super::testkit_validator())
    }

    fn with_validator(validator: Arc<dyn CatalogValidator>) -> Self {
        let tmp = TempDir::new("product-service");
        let paths = ProductPaths::from_root(tmp.join("app"));
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            validator,
        )
        .unwrap();
        Self {
            tmp,
            paths,
            service,
        }
    }

    fn job(&self) -> JobHandle {
        self.service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"))
    }

    fn catalog(&self) -> String {
        std::fs::read_to_string(&self.paths.catalog).unwrap()
    }
}

/// File names directly below `dir`, sorted; empty when `dir` does not exist.
fn names(dir: &Path) -> Vec<String> {
    let mut found = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    found.sort();
    found
}

fn any_plan(id: &str, version: &str) -> InstallPlan {
    InstallPlan {
        id: id.into(),
        backend: "llama-cpp".into(),
        label: "demo runtime".into(),
        version: version.into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::Archive {
            url: "https://downloads.example.invalid/demo.tar.gz".into(),
            sha256: "ab".repeat(32),
            format: ArchiveFormat::TarGz,
            executable: PathBuf::from("tool"),
            required_files: Vec::new(),
            strip_components: 1,
        },
        validation_args: vec!["--version".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

// ---- refresh ----------------------------------------------------------------------------

#[test]
fn refresh_snapshot_reports_a_missing_supervisor_without_failing() {
    let fixture = Fixture::new();
    fixture.service.inner.snapshot.lock_recover().status =
        Some(serde_json::json!({"stale": "from an earlier refresh"}));

    fixture.service.refresh_snapshot().unwrap();

    let snapshot = fixture.service.snapshot();
    assert!(snapshot.status.is_none(), "{:?}", snapshot.status);
    assert!(!snapshot.owns_supervisor);
    assert!(!snapshot.catalog.configured);
}

#[test]
fn refresh_snapshot_reloads_the_catalog_and_the_state_from_disk() {
    let fixture = Fixture::new();
    let text = catalog::upsert_model(&fixture.catalog(), &model_draft("alpha")).unwrap();
    std::fs::write(&fixture.paths.catalog, &text).unwrap();
    std::fs::write(
        &fixture.paths.state,
        r#"{"runtimes":[],"autostart_enabled":true}"#,
    )
    .unwrap();

    fixture.service.refresh_snapshot().unwrap();

    let snapshot = fixture.service.snapshot();
    assert_eq!(snapshot.catalog.models.len(), 1);
    assert!(snapshot.autostart_enabled);
}

fn model_draft(key: &str) -> ModelDraft {
    ModelDraft {
        key: key.into(),
        display_name: key.into(),
        backend: "llama-cpp".into(),
        runtime_id: "llama-cpp".into(),
        artifact: PathBuf::from(format!("{key}.gguf")),
        model_ref: None,
        context: 4096,
        fields: serde_json::json!({}),
    }
}

// ---- opening ----------------------------------------------------------------------------

#[test]
fn corrupt_state_is_reported_not_overwritten() {
    for (name, garbage) in [
        ("state", "{\"runtimes\": [broken"),
        ("catalog", "[settings\n"),
    ] {
        let tmp = TempDir::new("product-service-corrupt");
        let paths = ProductPaths::from_root(tmp.join("app"));
        storage::ensure_private_layout(&paths).unwrap();
        let file = if name == "state" {
            &paths.state
        } else {
            &paths.catalog
        };
        std::fs::write(file, garbage).unwrap();

        let error = ProductService::open_with_validator(
            paths.clone(),
            "unused".into(),
            Arc::new(AcceptAll),
        )
        .err()
        .unwrap_or_else(|| panic!("{name}: a corrupt file must stop the service from opening"));

        assert!(
            matches!(
                error,
                ProductError::Storage(StorageError::Parse { .. })
                    | ProductError::Catalog(CatalogError::Parse(_))
            ),
            "{name}: {error}"
        );
        let error = error.to_string();
        assert!(
            error.contains("parse") || error.contains("catalog TOML"),
            "{name}: {error}"
        );
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            garbage,
            "{name} was overwritten"
        );
    }
}

#[test]
fn opening_an_existing_catalog_does_not_rewrite_it() {
    let tmp = TempDir::new("product-service-existing");
    let paths = ProductPaths::from_root(tmp.join("app"));
    storage::ensure_private_layout(&paths).unwrap();
    let text = include_str!("../../../inference-brain.models.toml");
    std::fs::write(&paths.catalog, text).unwrap();

    let service =
        ProductService::open_with_validator(paths.clone(), "unused".into(), Arc::new(AcceptAll))
            .unwrap();

    assert_eq!(std::fs::read_to_string(&paths.catalog).unwrap(), text);
    assert!(service.snapshot().catalog.configured);
}

// ---- catalog changes go through validation ----------------------------------------------

fn catalog_with(models: &[&str], backend_kind: &str, extra: &str) -> String {
    let mut text = format!(
        r#"
[settings]
default_model = "{first}"
fallback_model = "{first}"
default_preset = "balanced"
default_port = 18081
model_dir = "models"

[presets.balanced]
args = []

[backends.llama-cpp]
kind = "{backend_kind}"
program = "runtimes/llama-cpp/llama-server"
"#,
        first = models.first().copied().unwrap_or("alpha")
    );
    for key in models {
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
backend = "llama-cpp"
hint = "test"
args = []
{extra}
"#
        ));
    }
    text
}

#[test]
fn catalog_accepts_the_example_catalog_through_the_validator() {
    let catalogs = [
        include_str!("../../../inference-brain.models.toml"),
        include_str!("../../../examples/freetoken.models.toml"),
        include_str!("../../../examples/ninfer.models.toml"),
        include_str!("../../../examples/strata.models.toml"),
        include_str!("../../../examples/vllm.models.toml"),
        include_str!("../../../examples/edge0.models.toml"),
        include_str!("../../../examples/basalt.models.toml"),
    ];
    for text in catalogs {
        let fixture = Fixture::validating();

        fixture.service.save_catalog(text).unwrap();

        assert_eq!(fixture.catalog(), text);
        assert!(fixture.service.snapshot().catalog.configured);
    }
}

#[test]
fn an_invalid_catalog_is_rejected_and_the_stored_one_is_kept() {
    let sensitive = r#"env = ["HF_TOKEN=hf_plain"]"#;
    let cases = [
        (
            "duplicate keys",
            catalog_with(&["alpha", "alpha"], "llama-cpp", ""),
            "duplicate model key `alpha`",
        ),
        (
            "unknown backend",
            catalog_with(&["alpha"], "bogus", ""),
            "unknown variant `bogus`",
        ),
        (
            "missing runtime",
            catalog_with(&["alpha"], "llama-cpp", "backend_runtime = \"absent\""),
            "missing backend runtime `absent`",
        ),
        (
            "plain-text secret",
            catalog_with(&["alpha"], "llama-cpp", sensitive),
            "sensitive environment value",
        ),
        ("not TOML", "[settings\n".to_owned(), "catalog TOML"),
    ];
    for (name, candidate, expected) in cases {
        let fixture = Fixture::validating();
        let before = fixture.catalog();

        let error = fixture
            .service
            .save_catalog(&candidate)
            .unwrap_err()
            .to_string();

        assert!(error.contains(expected), "{name}: {error}");
        assert_eq!(
            fixture.catalog(),
            before,
            "{name}: the stored catalog changed"
        );
        assert_eq!(
            fixture.service.snapshot().catalog.toml,
            before,
            "{name}: the snapshot changed"
        );
        assert!(
            names(&fixture.paths.staging).is_empty(),
            "{name}: a check file was left behind"
        );
    }
}

// ---- export -----------------------------------------------------------------------------

#[test]
fn export_catalog_writes_a_portable_copy_and_leaves_no_temporary_file() {
    let fixture = Fixture::new();
    let mut text = catalog::upsert_model(&fixture.catalog(), &model_draft("alpha")).unwrap();
    text = catalog::edit_model(
        &text,
        "alpha",
        &serde_json::json!({"file": "/home/someone/models/alpha.gguf", "env": ["HF_TOKEN=@credential:hf"]}),
    )
    .unwrap();
    fixture.service.save_catalog(&text).unwrap();
    let destination = fixture.tmp.join("shared/portable.toml");
    std::fs::create_dir(fixture.tmp.join("shared")).unwrap();

    let (value, _message) = fixture
        .service
        .run_action(
            ProductAction::ExportCatalog {
                destination: destination.clone(),
            },
            &fixture.job(),
        )
        .unwrap();

    assert_eq!(value["destination"], serde_json::json!(destination));
    let exported = std::fs::read_to_string(&destination).unwrap();
    assert_eq!(exported, catalog::portable_export(&text).unwrap());
    assert!(
        !exported.contains("/home/someone") && !exported.contains("HF_TOKEN"),
        "{exported}"
    );
    assert_eq!(names(&fixture.tmp.join("shared")), ["portable.toml"]);
}

#[test]
fn export_catalog_never_overwrites_and_needs_an_existing_folder() {
    let fixture = Fixture::new();
    let existing = fixture.tmp.write("mine.toml", "precious");
    let missing_folder = fixture.tmp.join("no-such-folder/out.toml");

    for (destination, expected) in [
        (existing.clone(), "already exists"),
        (missing_folder, "does not exist"),
    ] {
        let error = fixture
            .service
            .run_action(ProductAction::ExportCatalog { destination }, &fixture.job())
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
    }

    assert_eq!(std::fs::read_to_string(existing).unwrap(), "precious");
    assert!(!fixture.tmp.join("no-such-folder").exists());
}

// ---- installs that are refused before they touch the disk -------------------------------

#[test]
fn install_refuses_a_recipe_for_another_platform_or_architecture() {
    let fixture = Fixture::new();
    let mut other_arch = any_plan("demo", "1.0");
    other_arch.architecture = "riscv64".into();
    let mut other_platform = any_plan("demo", "1.0");
    other_platform.platform = if cfg!(windows) {
        ProductPlatform::Linux
    } else {
        ProductPlatform::Windows
    };

    for plan in [other_arch, other_platform] {
        let error = fixture
            .service
            .install_runtime(&fixture.service.binding(), &plan, &fixture.job())
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            "install recipe does not match the current platform and architecture"
        );
    }

    assert!(names(&fixture.paths.runtimes).is_empty());
    assert!(names(&fixture.paths.staging).is_empty());
}

#[test]
fn install_refuses_ids_and_versions_that_are_not_safe_folder_names() {
    let fixture = Fixture::new();
    let before = names(fixture.tmp.path());
    let long = "k".repeat(97);
    for unsafe_name in [
        "",
        ".",
        "..",
        "...",
        "../escape",
        "a/b",
        "a b",
        "a\\b",
        long.as_str(),
    ] {
        for (id, version) in [(unsafe_name, "1.0"), ("demo", unsafe_name)] {
            let error = fixture
                .service
                .install_runtime(
                    &fixture.service.binding(),
                    &any_plan(id, version),
                    &fixture.job(),
                )
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("cannot be used safely as a folder name"),
                "{id:?} {version:?}: {error}"
            );
        }
    }

    assert_eq!(
        names(fixture.tmp.path()),
        before,
        "nothing was created outside the data root"
    );
    assert!(names(&fixture.paths.runtimes).is_empty());
}

// ---- installs with a stand-in Python interpreter (Unix) ---------------------------------

#[cfg(unix)]
mod python_installs {
    use super::*;
    use crate::product::{JobSnapshot, JobStatus};
    use crate::testkit::backend::write_fake_server;
    use crate::testkit::{PATIENCE, wait_for, wait_until};
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::JoinHandle;

    fn state(fixture: &Fixture) -> PersistedState {
        fixture.service.persisted_state().unwrap()
    }

    /// The only job the service has, once it is no longer running.
    fn finished_job(fixture: &Fixture) -> JobSnapshot {
        wait_until("the job to finish", PATIENCE, || {
            fixture
                .service
                .snapshot()
                .jobs
                .first()
                .is_some_and(|job| !matches!(job.status, JobStatus::Queued | JobStatus::Running))
        });
        fixture.service.snapshot().jobs.remove(0)
    }

    /// `-m venv DIR` makes `DIR/bin/python` a copy of this script; `pip_body` is what
    /// `-m pip` does; everything else succeeds.
    fn fake_python(fixture: &Fixture, pip_body: &str) -> PathBuf {
        let python = fixture.tmp.join("host-python");
        write_fake_server(
            &python,
            &format!(
                r#"#!/usr/bin/env bash
[ "$1" = "-I" ] && shift
if [ "$1" = "-m" ] && [ "$2" = "venv" ]; then
  mkdir -p "$3/bin" && cp "$0" "$3/bin/python"
elif [ "$1" = "-m" ] && [ "$2" = "pip" ]; then
  {pip_body}
elif [ "$1" = "-c" ] && [[ "$2" == *version_info* ]]; then
  echo 3.12
fi
"#
            ),
        );
        python
    }

    fn python_plan(python: &Path, version: &str) -> InstallPlan {
        InstallPlan {
            source: InstallSource::PythonEnvironment {
                python: python.to_owned(),
                packages: vec!["demo==1.0".into()],
                executable: PathBuf::from("bin/python"),
                lock: crate::product::recipes::python_lock::test_reference(),
            },
            validation_args: vec!["-c".into(), "import demo".into()],
            ..any_plan("demo", version)
        }
    }

    #[test]
    fn a_finished_install_is_published_registered_and_recorded_in_the_catalog() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");

        let (value, message) = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        let version_root = fixture.paths.runtimes.join("demo/1.0");
        let program = version_root.join("bin/python");
        assert!(program.is_file());
        assert_eq!(
            value,
            serde_json::json!({"runtime": "demo", "version": "1.0", "program": program})
        );
        assert_eq!(
            message,
            "demo runtime installed and checked; no model was loaded"
        );
        assert!(
            names(&fixture.paths.staging).is_empty(),
            "the stage was not cleaned up"
        );
        let registered = state(&fixture).runtimes;
        assert_eq!(registered.len(), 1);
        assert_eq!(registered[0].ownership, RuntimeOwnership::Managed);
        assert_eq!(registered[0].program, program);
        assert_eq!(
            registered[0].runtime_dir.as_deref(),
            Some(version_root.as_path())
        );
        assert_eq!(registered[0].source.as_deref(), Some("PyPI: demo==1.0"));
        let catalog: toml::Table = fixture.catalog().parse().unwrap();
        assert_eq!(
            catalog["backends"]["demo"]["program"].as_str(),
            program.to_str()
        );
        assert_eq!(fixture.service.snapshot().runtimes.len(), 1);
    }

    #[test]
    fn a_newer_version_keeps_the_old_one_for_a_rollback() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        for version in ["1.0", "2.0"] {
            fixture
                .service
                .install_runtime(
                    &fixture.service.binding(),
                    &python_plan(&python, version),
                    &fixture.job(),
                )
                .unwrap();
        }
        let registered = state(&fixture).runtimes.remove(0);
        assert_eq!(registered.version, "2.0");
        assert_eq!(registered.previous.len(), 1);
        assert_eq!(registered.previous[0].version, "1.0");

        let (value, _) = fixture
            .service
            .run_action(
                ProductAction::RollbackRuntime { id: "demo".into() },
                &fixture.job(),
            )
            .unwrap();

        assert_eq!(value["version"], "1.0");
        let rolled_back = state(&fixture).runtimes.remove(0);
        assert_eq!(
            rolled_back.program,
            fixture.paths.runtimes.join("demo/1.0/bin/python")
        );
        assert_eq!(
            rolled_back.previous[0].version, "2.0",
            "the rollback is itself reversible"
        );
        let catalog: toml::Table = fixture.catalog().parse().unwrap();
        assert_eq!(
            catalog["backends"]["demo"]["program"].as_str(),
            rolled_back.program.to_str(),
            "the catalog follows the rollback"
        );
        assert!(
            fixture.paths.runtimes.join("demo/2.0").is_dir(),
            "no files are deleted"
        );
    }

    #[test]
    fn a_failed_install_removes_its_staging_directory_and_registers_nothing() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 3");
        let catalog_before = fixture.catalog();

        let error = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap_err()
            .to_string();

        assert_eq!(
            error,
            "Installing the packages failed: the installer stopped with an error"
        );
        assert!(
            names(&fixture.paths.staging).is_empty(),
            "{:?}",
            names(&fixture.paths.staging)
        );
        assert!(!fixture.paths.runtimes.join("demo/1.0").exists());
        assert!(state(&fixture).runtimes.is_empty());
        assert_eq!(fixture.catalog(), catalog_before);
    }

    #[test]
    fn install_cancellation_leaves_no_partial_install() {
        let fixture = Fixture::new();
        let pid_file = fixture.tmp.join("pip.pid");
        let python = fake_python(
            &fixture,
            &format!("echo $$ > {}; exec sleep 60", pid_file.display()),
        );
        let catalog_before = fixture.catalog();
        let job_id = fixture
            .service
            .dispatch(ProductAction::InstallRuntime {
                plan: python_plan(&python, "1.0"),
                runtime: None,
            })
            .unwrap();
        let pid: u32 = wait_for("the package step to start", PATIENCE, || {
            std::fs::read_to_string(&pid_file).ok()?.trim().parse().ok()
        });

        fixture.service.cancel_job(&job_id).unwrap();
        let job = finished_job(&fixture);

        assert_eq!(job.status, JobStatus::Cancelled, "{job:?}");
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists(),
            "the package step outlived the cancel"
        );
        assert!(
            names(&fixture.paths.staging).is_empty(),
            "{:?}",
            names(&fixture.paths.staging)
        );
        assert!(names(&fixture.paths.runtimes.join("demo")).is_empty());
        assert!(state(&fixture).runtimes.is_empty());
        assert_eq!(fixture.catalog(), catalog_before);
    }

    #[test]
    fn a_reinstall_of_the_registered_version_replaces_its_directory() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();
        fixture
            .tmp
            .write("app/runtimes/demo/1.0/left-over.txt", "old");

        // "Reinstall tested version" stages the build and swaps it in.
        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        let now = names(&fixture.paths.runtimes.join("demo/1.0"));
        assert!(!now.contains(&"left-over.txt".to_string()), "{now:?}");
        assert!(now.contains(&"bin".to_string()), "{now:?}");
        assert_eq!(names(&fixture.paths.runtimes.join("demo")), ["1.0"]);
        assert!(names(&fixture.paths.staging).is_empty());
        assert!(
            state(&fixture).runtimes[0].previous.is_empty(),
            "the replaced folder is no revision to return to"
        );
    }

    #[test]
    fn a_previous_revision_directory_is_never_installed_over() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        for version in ["1.0", "2.0"] {
            fixture
                .service
                .install_runtime(
                    &fixture.service.binding(),
                    &python_plan(&python, version),
                    &fixture.job(),
                )
                .unwrap();
        }
        fixture.tmp.write("app/runtimes/demo/1.0/kept.txt", "mine");

        // 1.0 is no longer the active version, but a rollback still needs it. A build with other
        // digests than the kept one is refused: its folder is not made again.
        let mut other = python_plan(&python, "1.0");
        let InstallSource::PythonEnvironment { lock, .. } = &mut other.source else {
            unreachable!("python_plan makes an environment");
        };
        lock.sha256 = "cd".repeat(32);
        let error = fixture
            .service
            .install_runtime(&fixture.service.binding(), &other, &fixture.job())
            .unwrap_err()
            .to_string();

        assert!(
            error.contains("runtime version directory already exists"),
            "{error}"
        );
        assert!(fixture.paths.runtimes.join("demo/1.0/bin/python").is_file());
        assert!(fixture.paths.runtimes.join("demo/1.0/kept.txt").is_file());
        assert_eq!(state(&fixture).runtimes[0].version, "2.0");

        // The kept build itself (the engine's "Update" after a roll back): it is the current one
        // again, as a roll back makes it, and its folder is not touched (928f76f2).
        let (_, message) = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        assert!(message.contains("nothing was downloaded"), "{message}");
        assert!(fixture.paths.runtimes.join("demo/1.0/kept.txt").is_file());
        let registered = state(&fixture).runtimes.remove(0);
        assert_eq!(registered.version, "1.0");
        assert_eq!(registered.previous[0].version, "2.0");
    }

    #[test]
    fn a_directory_linked_to_the_active_version_is_never_removed() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "2.0"),
                &fixture.job(),
            )
            .unwrap();
        std::os::unix::fs::symlink("2.0", fixture.paths.runtimes.join("demo/1.0")).unwrap();

        let error = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap_err()
            .to_string();

        assert!(
            error.contains("runtime version directory already exists"),
            "{error}"
        );
        assert!(fixture.paths.runtimes.join("demo/2.0/bin/python").is_file());
    }

    #[test]
    fn dot_names_are_refused_before_anything_is_touched() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "2.0"),
                &fixture.job(),
            )
            .unwrap();
        let before = names(fixture.tmp.path());

        // "." as the version names the runtime's own directory, with the active 2.0 inside it.
        for (id, version) in [
            ("demo", "."),
            ("demo", ".."),
            ("demo", "..."),
            (".", "demo"),
            ("..", "demo"),
        ] {
            let error = fixture
                .service
                .install_runtime(
                    &fixture.service.binding(),
                    &InstallPlan {
                        id: id.into(),
                        ..python_plan(&python, version)
                    },
                    &fixture.job(),
                )
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("cannot be used safely as a folder name"),
                "{id:?} {version:?}: {error}"
            );
        }

        assert!(fixture.paths.runtimes.join("demo/2.0/bin/python").is_file());
        assert_eq!(names(&fixture.paths.runtimes), ["demo"]);
        assert_eq!(names(fixture.tmp.path()), before);
        assert!(names(&fixture.paths.staging).is_empty());
    }

    /// What an interrupted install leaves: the published directory, a marker of the installer
    /// (`None`: no marker at all) and a file to tell the directory apart.
    fn leave_unfinished_install(fixture: &Fixture, marker: Option<(u32, Option<u64>)>) -> PathBuf {
        let version_root = fixture.paths.runtimes.join("demo/1.0");
        fixture.tmp.write(
            "app/runtimes/demo/1.0/keep.txt",
            "from an unfinished install",
        );
        if let Some((pid, birth)) = marker {
            std::fs::write(
                version_root.join(INSTALL_MARKER),
                serde_json::json!({"pid": pid, "birth": birth}).to_string(),
            )
            .unwrap();
        }
        version_root
    }

    /// A running process, killed and reaped on drop, whose pid and start time a marker can name.
    struct Installer(crate::platform::process::OwnedProcess);

    impl Installer {
        fn start() -> Self {
            let mut command = std::process::Command::new("sleep");
            command.arg("60");
            Self(crate::platform::process::spawn_owned(&mut command).unwrap())
        }

        fn marker(&self) -> (u32, Option<u64>) {
            let pid = self.0.id();
            (pid.get(), crate::platform::process::birth(pid))
        }

        /// The marker of a process that has finished since.
        fn finish(mut self) -> (u32, Option<u64>) {
            let marker = self.marker();
            self.0.kill_and_reap();
            marker
        }
    }

    impl Drop for Installer {
        fn drop(&mut self) {
            self.0.kill_and_reap();
        }
    }

    fn refusal(fixture: &Fixture, python: &Path) -> String {
        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(python, "1.0"),
                &fixture.job(),
            )
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn an_unmarked_leftover_is_refused_and_left_untouched() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let version_root = leave_unfinished_install(&fixture, None);

        let error = refusal(&fixture, &python);

        assert_eq!(
            error,
            format!(
                "runtime version directory already exists: {}. It was not left by an unfinished install of this program (no install marker), so it was left alone; remove it by hand if it is unused, then retry.",
                version_root.display()
            )
        );
        assert_eq!(names(&version_root), ["keep.txt"]);
        assert!(names(&fixture.paths.staging).is_empty());
        assert!(state(&fixture).runtimes.is_empty());
    }

    #[test]
    fn a_marker_that_is_not_a_marker_does_not_make_a_leftover_removable() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let version_root = leave_unfinished_install(&fixture, None);
        std::fs::write(version_root.join(INSTALL_MARKER), "not json").unwrap();

        let error = refusal(&fixture, &python);

        assert!(error.contains("no install marker"), "{error}");
        assert!(version_root.join("keep.txt").is_file());
    }

    #[test]
    fn a_marked_leftover_of_a_running_installer_is_refused() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let installer = Installer::start();
        let version_root = leave_unfinished_install(&fixture, Some(installer.marker()));

        let error = refusal(&fixture, &python);

        assert_eq!(
            error,
            format!(
                "runtime version directory already exists: {}. A process that is still running (pid {}) started an install here, so it was left alone; if that install is finished or abandoned, remove the directory by hand and retry.",
                version_root.display(),
                installer.marker().0
            )
        );
        assert_eq!(
            names(&version_root),
            [INSTALL_MARKER.to_string(), "keep.txt".to_string()]
        );
    }

    #[test]
    fn a_marked_leftover_of_a_finished_installer_is_removed_and_the_install_proceeds() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let marker = Installer::start().finish();
        let version_root = leave_unfinished_install(&fixture, Some(marker));

        let (_, message) = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        assert_eq!(
            message,
            "demo runtime installed and checked; no model was loaded"
        );
        assert_eq!(
            names(&version_root),
            ["bin", "ib-requirements.lock"],
            "the leftover file survived"
        );
        assert_eq!(state(&fixture).runtimes[0].version, "1.0");
    }

    #[test]
    fn a_marker_of_a_recycled_pid_does_not_protect_a_leftover() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let installer = Installer::start();
        let (pid, birth) = installer.marker();
        // The pid is alive, but it is another process than the one that wrote the marker.
        leave_unfinished_install(&fixture, Some((pid, birth.map(|birth| birth + 1))));

        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        assert_eq!(
            names(&fixture.paths.runtimes.join("demo/1.0")),
            ["bin", "ib-requirements.lock"]
        );
    }

    #[test]
    fn a_marker_of_this_process_is_an_earlier_failed_attempt_and_is_removed() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let own = InstallMarker::current();
        leave_unfinished_install(&fixture, Some((own.pid.get(), own.birth)));

        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        assert_eq!(
            names(&fixture.paths.runtimes.join("demo/1.0")),
            ["bin", "ib-requirements.lock"]
        );
    }

    #[test]
    fn the_install_marker_is_gone_once_the_runtime_is_registered() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");

        let (_, message) = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        assert_eq!(
            message,
            "demo runtime installed and checked; no model was loaded"
        );
        let version_root = fixture.paths.runtimes.join("demo/1.0");
        assert!(!version_root.join(INSTALL_MARKER).exists());
        assert_eq!(names(&version_root), ["bin", "ib-requirements.lock"]);
        assert!(InstallMarker::read(&version_root).is_none());
    }

    /// A validator that refuses every catalog, saying whether the install marker is in `.0`.
    struct Peek(PathBuf);

    impl CatalogValidator for Peek {
        fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
            let present = InstallMarker::read(&self.0).is_some();
            Err(Cause::message(if present {
                "marker present"
            } else {
                "marker missing"
            }))
        }
    }

    #[test]
    fn the_marker_is_in_the_directory_when_it_is_published() {
        // The validator sees the candidate catalog after the directory has its final name.
        let tmp = TempDir::new("product-marker");
        let version_root = tmp.join("app/runtimes/demo/1.0");
        let fixture = {
            let paths = ProductPaths::from_root(tmp.join("app"));
            let service = ProductService::open_with_validator(
                paths.clone(),
                "unused-control-binary".into(),
                Arc::new(Peek(version_root.clone())),
            )
            .unwrap();
            Fixture {
                tmp,
                paths,
                service,
            }
        };
        std::fs::write(
            &fixture.paths.catalog,
            catalog::upsert_model(&fixture.catalog(), &model_draft("alpha")).unwrap(),
        )
        .unwrap();
        let python = fake_python(&fixture, "exit 0");

        let error = refusal(&fixture, &python);

        assert!(error.starts_with("marker present"), "{error}");
        assert!(
            !version_root.exists(),
            "a failed install removes its directory"
        );
    }

    #[test]
    fn a_symlinked_version_directory_is_refused_and_its_target_untouched() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        // Even a target that looks like a dead installer's work is not reached through a link.
        let target = fixture.paths.runtimes.join("other/9.9");
        fixture
            .tmp
            .write("app/runtimes/other/9.9/keep.txt", "not yours");
        let dead = Installer::start().finish();
        std::fs::write(
            target.join(INSTALL_MARKER),
            serde_json::json!({"pid": dead.0, "birth": dead.1}).to_string(),
        )
        .unwrap();
        std::fs::create_dir_all(fixture.paths.runtimes.join("demo")).unwrap();
        let link = fixture.paths.runtimes.join("demo/1.0");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let error = refusal(&fixture, &python);

        assert!(error.contains("It is not a plain directory"), "{error}");
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(target.join("keep.txt").is_file());
        assert!(target.join(INSTALL_MARKER).is_file());
    }

    #[test]
    fn a_leftover_outside_the_runtimes_own_directory_is_refused() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        // `runtimes/demo` is a link to another directory under the managed root.
        fixture
            .tmp
            .write("app/runtimes/elsewhere/1.0/keep.txt", "not under demo");
        let dead = Installer::start().finish();
        std::fs::write(
            fixture
                .paths
                .runtimes
                .join("elsewhere/1.0")
                .join(INSTALL_MARKER),
            serde_json::json!({"pid": dead.0, "birth": dead.1}).to_string(),
        )
        .unwrap();
        std::os::unix::fs::symlink(
            fixture.paths.runtimes.join("elsewhere"),
            fixture.paths.runtimes.join("demo"),
        )
        .unwrap();

        let error = refusal(&fixture, &python);

        assert!(
            error.contains("not directly inside the runtime's own directory"),
            "{error}"
        );
        assert!(
            fixture
                .paths
                .runtimes
                .join("elsewhere/1.0/keep.txt")
                .is_file()
        );
    }

    #[test]
    fn a_directory_an_overlay_points_at_is_safe_because_nothing_marked_it() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        // Placed by hand and referenced only from the local overlay beside the catalog, which the
        // service does not read: the missing marker is what protects it.
        let version_root = leave_unfinished_install(&fixture, None);
        std::fs::write(
            fixture
                .paths
                .catalog
                .with_file_name("inference-brain.local.toml"),
            format!(
                "[backends.demo]\nruntime_dir = {:?}\n",
                version_root.display().to_string()
            ),
        )
        .unwrap();

        let error = refusal(&fixture, &python);

        assert!(error.contains("no install marker"), "{error}");
        assert_eq!(names(&version_root), ["keep.txt"]);
    }

    #[test]
    fn links_inside_a_removed_leftover_are_not_followed() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let outside = fixture.tmp.join("outside");
        fixture.tmp.write("outside/precious.txt", "keep me");
        let marker = Installer::start().finish();
        let version_root = leave_unfinished_install(&fixture, Some(marker));
        std::os::unix::fs::symlink(&outside, version_root.join("link")).unwrap();

        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();

        assert_eq!(names(&version_root), ["bin", "ib-requirements.lock"]);
        assert_eq!(names(&outside), ["precious.txt"]);
    }

    #[test]
    fn a_leftover_directory_that_cannot_be_removed_stops_the_install_with_the_reason() {
        if running_as_root() {
            return;
        }
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        let marker = Installer::start().finish();
        leave_unfinished_install(&fixture, Some(marker));
        fixture
            .tmp
            .write("app/runtimes/demo/1.0/sub/file.txt", "stuck");
        let _pinned = Pinned::new(&fixture.paths.runtimes.join("demo/1.0/sub"));

        let error = refusal(&fixture, &python);

        assert!(
            error.contains("was left by an unfinished install and could not be removed"),
            "{error}"
        );
        assert!(error.contains("demo/1.0"), "{error}");
        assert!(state(&fixture).runtimes.is_empty());
    }

    /// A catalog validator that rejects the candidate after making `pin` unremovable.
    struct PinThenReject(std::sync::Mutex<Option<PathBuf>>);

    impl CatalogValidator for PinThenReject {
        fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
            if let Some(path) = self.0.lock_recover().as_ref() {
                set_mode(path, 0o555);
            }
            Err(Cause::message("catalog rejected"))
        }
    }

    #[test]
    fn a_failed_catalog_save_reports_the_version_directory_it_could_not_remove() {
        if running_as_root() {
            return;
        }
        let validator = std::sync::Arc::new(PinThenReject(std::sync::Mutex::new(None)));
        let fixture = Fixture::with_validator(validator.clone());
        // A catalog with a model is "configured", so a change is validated.
        std::fs::write(
            &fixture.paths.catalog,
            catalog::upsert_model(&fixture.catalog(), &model_draft("alpha")).unwrap(),
        )
        .unwrap();
        let runtime_root = fixture.paths.runtimes.join("demo");
        *validator.0.lock_recover() = Some(runtime_root.clone());
        let _restore = Pinned::restoring(&runtime_root);
        let python = fake_python(&fixture, "exit 0");

        let error = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap_err()
            .to_string();

        assert!(
            error.starts_with("catalog rejected; could not remove "),
            "{error}"
        );
        assert!(error.contains("demo/1.0"), "{error}");
    }

    #[test]
    fn removing_a_runtime_reports_superseded_versions_it_could_not_delete() {
        if running_as_root() {
            return;
        }
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        for version in ["1.0", "2.0"] {
            fixture
                .service
                .install_runtime(
                    &fixture.service.binding(),
                    &python_plan(&python, version),
                    &fixture.job(),
                )
                .unwrap();
        }
        fixture
            .tmp
            .write("app/runtimes/demo/1.0/sub/file.txt", "stuck");
        let _pinned = Pinned::new(&fixture.paths.runtimes.join("demo/1.0/sub"));

        let (value, message) = fixture
            .service
            .run_action(
                ProductAction::RemoveRuntime {
                    id: "demo".into(),
                    delete_files: true,
                },
                &fixture.job(),
            )
            .unwrap();

        assert_eq!(value["files_deleted"], true);
        assert!(
            message.starts_with("Runtime registration removed. Warning: remove managed path "),
            "{message}"
        );
        assert!(message.contains("demo/1.0"), "{message}");
        assert!(state(&fixture).runtimes.is_empty());
        assert!(!fixture.paths.runtimes.join("demo/2.0").exists());
    }

    /// A marker that names a process that has finished, as an install that died after it
    /// registered the runtime would leave it.
    fn plant_dead_marker(directory: &Path) {
        let (pid, birth) = Installer::start().finish();
        std::fs::write(
            directory.join(INSTALL_MARKER),
            serde_json::json!({"pid": pid, "birth": birth}).to_string(),
        )
        .unwrap();
    }

    fn remove_runtime(fixture: &Fixture, id: &str, delete_files: bool) -> String {
        let (_, message) = fixture
            .service
            .run_action(
                ProductAction::RemoveRuntime {
                    id: id.into(),
                    delete_files,
                },
                &fixture.job(),
            )
            .unwrap();
        message
    }

    #[test]
    fn keeping_the_files_of_a_removed_runtime_also_keeps_a_later_install_from_replacing_them() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        for version in ["1.0", "2.0"] {
            fixture
                .service
                .install_runtime(
                    &fixture.service.binding(),
                    &python_plan(&python, version),
                    &fixture.job(),
                )
                .unwrap();
        }
        let current = fixture.paths.runtimes.join("demo/2.0");
        let superseded = fixture.paths.runtimes.join("demo/1.0");
        plant_dead_marker(&current);
        plant_dead_marker(&superseded);

        let message = remove_runtime(&fixture, "demo", false);

        assert_eq!(message, "Runtime registration removed");
        for kept in [&current, &superseded] {
            assert_eq!(
                names(kept),
                ["bin", "ib-requirements.lock"],
                "the marker stayed in {kept:?}"
            );
        }
        assert!(state(&fixture).runtimes.is_empty());
        // Installing the same version again no longer finds the proof it needs to replace the
        // directory, so it stops and leaves the kept files alone.
        let error = fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "2.0"),
                &fixture.job(),
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("no install marker"), "{error}");
        assert_eq!(names(&current), ["bin", "ib-requirements.lock"]);
    }

    #[test]
    fn deleting_the_files_of_a_removed_runtime_leaves_nothing_behind() {
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();
        plant_dead_marker(&fixture.paths.runtimes.join("demo/1.0"));

        let message = remove_runtime(&fixture, "demo", true);

        assert_eq!(message, "Runtime registration removed");
        assert!(!fixture.paths.runtimes.join("demo/1.0").exists());
    }

    #[test]
    fn a_file_in_an_adopted_directory_is_never_taken_for_a_marker_to_remove() {
        let fixture = Fixture::new();
        let directory = fixture.tmp.join("their-install");
        std::fs::create_dir(&directory).unwrap();
        let program = fixture.tmp.write("their-install/server", "#!/bin/sh\n");
        std::fs::write(directory.join(INSTALL_MARKER), "theirs").unwrap();
        let mut registration = RuntimeRegistration {
            id: "theirs".into(),
            backend: "llama-cpp".into(),
            label: "theirs".into(),
            version: "1.0".into(),
            program,
            runtime_dir: Some(directory.clone()),
            ownership: RuntimeOwnership::Adopted,
            source: None,
            integrity: None,
            previous: Vec::new(),
        };
        registration.runtime_dir = Some(directory.clone());
        fixture
            .service
            .run_action(ProductAction::AdoptRuntime { registration }, &fixture.job())
            .unwrap();

        remove_runtime(&fixture, "theirs", false);

        assert_eq!(
            std::fs::read_to_string(directory.join(INSTALL_MARKER)).unwrap(),
            "theirs"
        );
    }

    #[test]
    fn a_marker_that_cannot_be_removed_is_reported_with_the_removal() {
        if running_as_root() {
            return;
        }
        let fixture = Fixture::new();
        let python = fake_python(&fixture, "exit 0");
        fixture
            .service
            .install_runtime(
                &fixture.service.binding(),
                &python_plan(&python, "1.0"),
                &fixture.job(),
            )
            .unwrap();
        let kept = fixture.paths.runtimes.join("demo/1.0");
        plant_dead_marker(&kept);
        let _pinned = Pinned::new(&kept);

        let message = remove_runtime(&fixture, "demo", false);

        assert_eq!(
            message,
            format!(
                "Runtime registration removed. Warning: could not remove the install marker in {}: Permission denied (os error 13); a later install of this version stops until it is removed",
                kept.display()
            )
        );
        assert!(state(&fixture).runtimes.is_empty());
    }

    #[test]
    fn a_cleanup_that_has_nothing_to_remove_has_nothing_to_report() {
        let fixture = Fixture::new();

        assert!(cleanup_failure(&fixture.tmp.join("never-created")).is_none());
        assert_eq!(
            with_warnings("done", &["one".into(), "two".into()]),
            "done. Warning: one; two"
        );
        assert_eq!(with_warnings("done", &[]), "done");
        assert_eq!(
            ProductError::StagingExists.with_cleanup(None).to_string(),
            "staging path already exists; refresh the setup screen and retry"
        );
        let failure = RemoveFailed {
            directory: PathBuf::from("/data/x"),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        };
        assert_eq!(
            ProductError::StagingExists
                .with_cleanup(Some(failure))
                .to_string(),
            "staging path already exists; refresh the setup screen and retry; could not remove /data/x: permission denied"
        );
    }

    fn running_as_root() -> bool {
        crate::platform::fs::is_root()
    }

    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        // best effort: the path may be gone already when a guard restores it
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }

    /// A directory whose entries cannot be removed while the guard lives; the permissions are
    /// restored on drop so the fixture can delete the tree.
    struct Pinned(PathBuf);

    impl Pinned {
        fn new(path: &Path) -> Self {
            set_mode(path, 0o555);
            Self(path.to_owned())
        }

        /// Restores `path` on drop; something else pins it later.
        fn restoring(path: &Path) -> Self {
            Self(path.to_owned())
        }
    }

    impl Drop for Pinned {
        fn drop(&mut self) {
            set_mode(&self.0, 0o755);
        }
    }

    // ---- refresh against a live endpoint ------------------------------------------------

    /// A supervisor reduced to `GET /status`: answers every request with `body` and closes.
    struct FakeSupervisor {
        socket: PathBuf,
        stop: std::sync::Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    /// Answers each connection with `body` until `stop` is set; the connection that finds it set
    /// is the wake-up and gets no answer.
    fn serve_until_stopped(listener: &UnixListener, stop: &AtomicBool, body: &'static str) {
        for stream in listener.incoming().flatten() {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            respond(stream, body);
        }
    }

    impl FakeSupervisor {
        fn start(socket: &Path, body: &'static str) -> Self {
            let listener = UnixListener::bind(socket).unwrap();
            let stop = std::sync::Arc::new(AtomicBool::new(false));
            let thread = std::thread::spawn({
                let stop = std::sync::Arc::clone(&stop);
                move || serve_until_stopped(&listener, &stop, body)
            });
            Self {
                socket: socket.to_owned(),
                stop,
                thread: Some(thread),
            }
        }
    }

    fn respond(mut stream: UnixStream, body: &str) {
        let mut head = Vec::new();
        let mut chunk = [0u8; 1024];
        while !head.windows(4).any(|window| window == b"\r\n\r\n") {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(read) => head.extend_from_slice(&chunk[..read]),
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        // best effort: a client that stopped reading has nothing left to fail
        let _ = stream.write_all(response.as_bytes());
    }

    impl Drop for FakeSupervisor {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // best effort: a connection wakes the blocked accept so the thread can end
            let _ = UnixStream::connect(&self.socket);
            if let Some(thread) = self.thread.take() {
                // best effort: a server thread that panicked already failed the test
                let _ = thread.join();
            }
        }
    }

    #[test]
    fn refresh_snapshot_reads_the_status_of_a_live_supervisor_and_drops_it_when_it_is_gone() {
        let fixture = Fixture::new();
        let supervisor = FakeSupervisor::start(
            &fixture.paths.socket,
            r#"{"startup":{"state":"ready"},"current_model":"alpha"}"#,
        );

        fixture.service.refresh_snapshot().unwrap();
        let live = fixture.service.snapshot();
        assert_eq!(live.status.as_ref().unwrap()["startup"]["state"], "ready");
        assert!(!live.owns_supervisor, "an attached supervisor is not ours");

        drop(supervisor);
        fixture.service.refresh_snapshot().unwrap();
        assert!(fixture.service.snapshot().status.is_none());
    }

    #[test]
    fn a_word_from_a_newer_supervisor_reaches_the_snapshot_as_unknown() {
        let fixture = Fixture::new();
        let _supervisor = FakeSupervisor::start(
            &fixture.paths.socket,
            r#"{"state":"hibernating","model":"alpha","startup":{"state":"warming_up"},"future":1}"#,
        );

        fixture.service.refresh_snapshot().unwrap();

        let status = fixture.service.snapshot().status.expect("a supervisor");
        assert_eq!(status["state"], "unknown");
        assert_eq!(status["startup"]["state"], "unknown");
        assert_eq!(status["model"], "alpha", "the rest is read");
        assert!(
            status.get("future").is_none(),
            "a key the type lacks is dropped"
        );
    }

    #[test]
    fn a_reply_that_is_not_json_reads_as_no_supervisor() {
        let fixture = Fixture::new();
        let _supervisor = FakeSupervisor::start(&fixture.paths.socket, "not a status");

        fixture.service.refresh_snapshot().unwrap();

        assert!(fixture.service.snapshot().status.is_none());
    }
}
