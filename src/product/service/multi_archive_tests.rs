//! `ProductService::install_runtime` with a plan of several archives (the synthetic Strata layout
//! of `archive::strata_layout_tests`, served by loopback servers): the runtime is published and
//! registered as `Managed` with the version root as its `runtime_dir`; a bad digest on the second
//! archive, a failed check and a cancel between the archives publish nothing and leave no staging
//! directory; and a rollback restores the previous revision. Unix only: the checks run scripts.
//!
//! The data root is a `TempDir`. The HTTPS rule of the plan is lifted for loopback by a guard
//! each thread that installs holds (`archive::LoopbackHttp`, test builds only).

use super::*;
use crate::product::archive::LoopbackHttp;
use crate::product::archive::strata_layout_tests::{
    self as layout, ENGINE_BROKEN, ENGINE_OK, archive_of, control_members, engine_members,
};
use crate::product::fetch::range_server_tests::{Behavior, RangeServer};
use crate::product::jobs::JobHandle;
use crate::product::service::actions::ActionResult;
use crate::product::{InstallPlan, ProductPaths, RuntimeOwnership};
use crate::testkit::{PATIENCE, TempDir, wait_until};

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

pub(super) struct Fixture {
    pub(super) tmp: TempDir,
    pub(super) paths: ProductPaths,
    pub(super) service: ProductService,
    /// The thread of the test may install from loopback.
    _loopback: LoopbackHttp,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let tmp = TempDir::new("product-multi-archive");
        let paths = ProductPaths::from_root(tmp.join("app"));
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .unwrap();
        Self {
            tmp,
            paths,
            service,
            _loopback: LoopbackHttp::allow(),
        }
    }

    pub(super) fn job(&self) -> JobHandle {
        self.service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"))
    }

    pub(super) fn catalog(&self) -> String {
        std::fs::read_to_string(&self.paths.catalog).unwrap()
    }

    pub(super) fn state(&self) -> PersistedState {
        self.service.persisted_state().unwrap()
    }

    pub(super) fn install(&self, plan: &InstallPlan) -> ActionResult {
        self.service
            .install_runtime(&self.service.binding(), plan, &self.job())
    }

    pub(super) fn version_root(&self, version: &str) -> PathBuf {
        self.paths.runtimes.join("strata").join(version)
    }
}

/// File names directly below `dir`, sorted; empty when `dir` does not exist.
pub(super) fn names(dir: &Path) -> Vec<String> {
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

/// The two archives of a release behind two loopback servers.
pub(super) struct Release {
    pub(super) control: RangeServer,
    pub(super) engine: RangeServer,
    pub(super) digests: [String; 2],
}

impl Release {
    /// An engine whose `strata` prints `strata 0.1.55`; `tag` makes its bytes (and so its
    /// digest) differ from another release's.
    pub(super) fn new(tag: &str) -> Self {
        Self::of(
            engine_members(ENGINE_OK),
            tag,
            Behavior::Serve { cut: None },
        )
    }

    pub(super) fn of(engine: layout::Members, tag: &str, behavior: Behavior) -> Self {
        let mut control = control_members();
        control.push(layout::note(tag));
        let (control, engine) = (archive_of(control), archive_of(engine));
        Self {
            digests: [layout::digest(&control), layout::digest(&engine)],
            control: RangeServer::start(&control, vec![Behavior::Serve { cut: None }]),
            engine: RangeServer::start(&engine, vec![behavior]),
        }
    }

    pub(super) fn plan(&self, version: &str) -> InstallPlan {
        layout::plan(
            version,
            [self.control.url(), self.engine.url()],
            self.digests.clone(),
        )
    }
}

#[test]
fn a_two_archive_plan_is_installed_and_registered_as_managed_at_the_version_root() {
    let fixture = Fixture::new();
    let release = Release::new("one");
    let plan = release.plan("0.2.9");

    let (value, message) = fixture.install(&plan).unwrap();

    let version_root = fixture.version_root("0.2.9");
    let program = version_root.join("python/bin/python3");
    assert!(program.is_file());
    assert_eq!(
        value,
        serde_json::json!({"runtime": "strata", "version": "0.2.9", "program": program})
    );
    assert_eq!(message, "Strata installed and checked; no model was loaded");
    for member in [
        "bin/strata",
        "engine/strata",
        "engine/BUILD.json",
        "serve/server.py",
    ] {
        assert!(version_root.join(member).is_file(), "{member}");
    }
    assert_eq!(
        std::fs::read_link(version_root.join("python/share/terminfo/0/00")).unwrap(),
        Path::new("../a/aterm")
    );
    assert!(
        names(&fixture.paths.staging).is_empty(),
        "{:?}",
        names(&fixture.paths.staging)
    );
    assert!(
        !version_root.join(INSTALL_MARKER).exists(),
        "the directory is no longer an unfinished install"
    );
    let registered = fixture.state().runtimes;
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0].ownership, RuntimeOwnership::Managed);
    assert_eq!(registered[0].program, program);
    assert_eq!(
        registered[0].runtime_dir.as_deref(),
        Some(version_root.as_path())
    );
    assert_eq!(
        registered[0].source.as_deref(),
        Some(format!("{}, {}", release.control.url(), release.engine.url()).as_str())
    );
    assert_eq!(
        registered[0].integrity.as_deref(),
        Some(
            format!(
                "sha256:{}, sha256:{}",
                release.digests[0], release.digests[1]
            )
            .as_str()
        )
    );
    let catalog: toml::Table = fixture.catalog().parse().unwrap();
    assert_eq!(
        catalog["backends"]["strata"]["program"].as_str(),
        program.to_str()
    );
    assert_eq!(fixture.service.snapshot().runtimes.len(), 1);
}

#[test]
fn a_bad_digest_on_the_second_archive_publishes_nothing_and_cleans_the_staging() {
    let fixture = Fixture::new();
    let mut release = Release::new("one");
    release.digests[1] = "0".repeat(64);
    let catalog_before = fixture.catalog();

    let error = fixture
        .install(&release.plan("0.2.9"))
        .unwrap_err()
        .to_string();

    assert!(
        error.starts_with("archive 2 of 2 (runtime.tar.gz): SHA-256 mismatch: expected 000"),
        "{error}"
    );
    assert!(names(&fixture.paths.staging).is_empty());
    assert!(names(&fixture.paths.runtimes.join("strata")).is_empty());
    assert!(fixture.state().runtimes.is_empty());
    assert_eq!(fixture.catalog(), catalog_before);
}

#[test]
fn a_check_that_fails_publishes_nothing_and_cleans_the_staging() {
    let fixture = Fixture::new();
    let release = Release::of(
        engine_members(ENGINE_BROKEN),
        "one",
        Behavior::Serve { cut: None },
    );
    let catalog_before = fixture.catalog();

    let error = fixture
        .install(&release.plan("0.2.9"))
        .unwrap_err()
        .to_string();

    assert!(
        error.starts_with("check \"the engine\" failed: "),
        "{error}"
    );
    assert!(names(&fixture.paths.staging).is_empty());
    assert!(names(&fixture.paths.runtimes.join("strata")).is_empty());
    assert!(fixture.state().runtimes.is_empty());
    assert_eq!(fixture.catalog(), catalog_before);
}

#[test]
fn a_cancel_between_the_archives_cleans_up() {
    let fixture = Fixture::new();
    let release = Release::of(
        engine_members(ENGINE_OK),
        "one",
        Behavior::Gated { first: 16 },
    );
    let catalog_before = fixture.catalog();
    let (service, plan, job) = (
        fixture.service.clone(),
        release.plan("0.2.9"),
        fixture.job(),
    );
    let cancel = job.clone();
    let installing = std::thread::spawn(move || {
        let _loopback = LoopbackHttp::allow();
        service.install_runtime(&service.binding(), &plan, &job)
    });
    wait_until("the second archive to be asked for", PATIENCE, || {
        !release.engine.requests().is_empty()
    });

    fixture.service.cancel_job(cancel.id()).unwrap();
    release.engine.release();
    let error = installing.join().unwrap().unwrap_err();

    assert!(error.is_cancelled(), "{error:?}");
    assert!(names(&fixture.paths.staging).is_empty());
    assert!(names(&fixture.paths.runtimes.join("strata")).is_empty());
    assert!(fixture.state().runtimes.is_empty());
    assert_eq!(fixture.catalog(), catalog_before);
}

#[test]
fn a_rollback_restores_the_previous_revision() {
    let fixture = Fixture::new();
    let (first, second) = (Release::new("one"), Release::new("two"));
    fixture.install(&first.plan("0.2.9")).unwrap();
    fixture.install(&second.plan("0.2.10")).unwrap();
    let current = fixture.state().runtimes.remove(0);
    assert_eq!(current.version, "0.2.10");
    assert_eq!(current.previous.len(), 1);
    assert_eq!(current.previous[0].version, "0.2.9");

    let (value, _) = fixture
        .service
        .run_action(
            ProductAction::RollbackRuntime {
                id: "strata".into(),
            },
            &fixture.job(),
        )
        .unwrap();

    assert_eq!(value["version"], "0.2.9");
    let restored = fixture.state().runtimes.remove(0);
    let first_root = fixture.version_root("0.2.9");
    assert_eq!(restored.version, "0.2.9");
    assert_eq!(restored.runtime_dir.as_deref(), Some(first_root.as_path()));
    assert_eq!(restored.program, first_root.join("python/bin/python3"));
    assert!(restored.program.is_file());
    assert_eq!(
        restored.integrity.as_deref(),
        Some(format!("sha256:{}, sha256:{}", first.digests[0], first.digests[1]).as_str()),
        "the digests of the revision that is current again"
    );
    assert_eq!(restored.previous[0].version, "0.2.10");
    let catalog: toml::Table = fixture.catalog().parse().unwrap();
    assert_eq!(
        catalog["backends"]["strata"]["program"].as_str(),
        restored.program.to_str(),
        "the catalog follows the rollback"
    );
    assert!(
        fixture
            .version_root("0.2.10")
            .join("engine/strata")
            .is_file(),
        "no files are deleted"
    );
}

/// After a roll back from a build that could not start, a corrected recipe names other files for the
/// same version: they take the folder of the kept build.
#[test]
fn other_files_of_a_kept_version_replace_its_folder() {
    let fixture = Fixture::new();
    let (first, broken, corrected) = (
        Release::new("one"),
        Release::new("two"),
        Release::new("three"),
    );
    fixture.install(&first.plan("0.2.9")).unwrap();
    fixture.install(&broken.plan("0.2.10")).unwrap();
    let rollback = ProductAction::RollbackRuntime {
        id: "strata".into(),
    };
    fixture
        .service
        .run_action(rollback, &fixture.job())
        .unwrap();

    fixture.install(&corrected.plan("0.2.10")).unwrap();

    let current = fixture.state().runtimes.remove(0);
    assert_eq!(current.version, "0.2.10");
    assert_eq!(
        current.integrity.as_deref(),
        Some(
            format!(
                "sha256:{}, sha256:{}",
                corrected.digests[0], corrected.digests[1]
            )
            .as_str()
        )
    );
    assert_eq!(current.previous.len(), 1);
    assert_eq!(current.previous[0].version, "0.2.9");
    assert_eq!(
        names(&fixture.paths.runtimes.join("strata")),
        ["0.2.10", "0.2.9"],
        "the replaced build left nothing beside it"
    );
}

#[test]
fn a_failed_upgrade_leaves_the_installed_revision_as_it_was() {
    let fixture = Fixture::new();
    let first = Release::new("one");
    fixture.install(&first.plan("0.2.9")).unwrap();
    let before = fixture.state();
    let catalog_before = fixture.catalog();
    let mut second = Release::new("two");
    second.digests[1] = "f".repeat(64);

    fixture.install(&second.plan("0.2.10")).unwrap_err();

    assert_eq!(names(&fixture.paths.runtimes.join("strata")), ["0.2.9"]);
    assert!(names(&fixture.paths.staging).is_empty());
    let after = fixture.state();
    assert_eq!(after.runtimes.len(), 1);
    assert_eq!(after.runtimes[0].version, "0.2.9");
    assert_eq!(after.runtimes[0].program, before.runtimes[0].program);
    assert!(after.runtimes[0].previous.is_empty());
    assert_eq!(fixture.catalog(), catalog_before);
}
