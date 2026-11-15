//! Two builds of one release beside each other (a tracker item of the self-test): the folder of an
//! install carries the build (`b11574-cuda-13.4`), so installing another build of the version that
//! is registered is no longer refused, the installed one stays as the revision a rollback returns
//! to, and an install made before builds had folders (`b11574`) keeps its folder. A python plan
//! stands in for the archive: the folder is a property of the plan, whatever its source.
#![cfg(unix)]

use super::*;
use crate::backend_kind::GpuVendor;
use crate::product::engine_facts::{NoFeed, Sources, SystemWsl};
use crate::product::recipes::{CudaRuntime, GpuStack};
use crate::product::{
    GpuDevice, InstallPlan, InstallSource, ProductPaths, ProductPlatform, RuntimeOwnership,
};
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::path::PathBuf;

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
        let tmp = TempDir::new("product-build-beside");
        let paths = ProductPaths::from_root(tmp.join("app"));
        // A PC with an NVIDIA card, CUDA 13 and Vulkan, whatever this machine has.
        let pc = Sources::with(
            ProductPlatform::Linux,
            Box::new(NoFeed),
            Box::new(SystemWsl),
        )
        .with_gpu_stack(GpuStack {
            vulkan_loader: true,
            vulkan_drivers: vec![GpuVendor::Nvidia],
            cuda_runtimes: vec![(13, CudaRuntime::Fits)],
        });
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .unwrap()
        .with_engine_sources(pc);
        service.inner.snapshot.lock_recover().hardware.gpu = vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".into(),
            memory_mib: Some(32_607),
            driver: Some("615.78.08".into()),
            compute_cap: None,
        }];
        Self {
            tmp,
            paths,
            service,
        }
    }

    fn job(&self) -> crate::product::jobs::JobHandle {
        self.service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"))
    }

    /// A stand-in for the host's Python: `-m venv DIR` makes `DIR/bin/python` a copy of it.
    fn python(&self) -> PathBuf {
        let python = self.tmp.join("host-python");
        write_fake_server(
            &python,
            "#!/usr/bin/env bash\n[ \"$1\" = \"-I\" ] && shift\nif [ \"$1\" = \"-m\" ] && [ \"$2\" = \"venv\" ]; then\n  mkdir -p \"$3/bin\" && cp \"$0\" \"$3/bin/python\"\nelif [ \"$1\" = \"-c\" ] && [[ \"$2\" == *version_info* ]]; then\n  echo 3.12\nfi\n",
        );
        python
    }

    fn plan(&self, version: &str, variant: Option<&str>) -> InstallPlan {
        InstallPlan {
            id: "demo".into(),
            backend: "llama-cpp".into(),
            label: "demo runtime".into(),
            version: version.into(),
            platform: ProductPlatform::current(),
            architecture: std::env::consts::ARCH.into(),
            source: InstallSource::PythonEnvironment {
                python: self.python(),
                packages: vec!["demo==1.0".into()],
                executable: PathBuf::from("bin/python"),
                lock: crate::product::recipes::python_lock::test_reference(),
            },
            validation_args: vec!["-c".into(), "import demo".into()],
            known_download_bytes: None,
            requirements: Vec::new(),
            build: None,
            variant: variant.map(str::to_owned),
        }
    }

    fn install(&self, plan: &InstallPlan) -> Result<(), ProductError> {
        self.service
            .install_runtime(&self.service.binding(), plan, &self.job())
            .map(|_| ())
    }

    fn registered(&self) -> RuntimeRegistration {
        self.service.persisted_state().unwrap().runtimes.remove(0)
    }
}

#[test]
fn the_folder_of_a_plan_is_the_version_for_the_processor_build_and_the_build_for_any_other() {
    let fixture = Fixture::new();
    for (variant, folder) in [
        (None, "b11574"),
        (Some("cpu"), "b11574"),
        (Some("vulkan"), "b11574-vulkan"),
        (Some("cuda-13.4"), "b11574-cuda-13.4"),
    ] {
        assert_eq!(
            fixture.plan("b11574", variant).folder(),
            folder,
            "{variant:?}"
        );
    }
}

#[test]
fn another_build_of_the_registered_version_is_installed_beside_it_and_the_first_is_kept() {
    let fixture = Fixture::new();
    // The install of a release before builds had folders: `b11574`, whatever it was.
    fixture.install(&fixture.plan("b11574", None)).unwrap();
    let first = fixture.registered();
    assert_eq!(
        first.runtime_dir.as_deref(),
        Some(fixture.paths.runtimes.join("demo/b11574").as_path())
    );

    fixture
        .install(&fixture.plan("b11574", Some("cuda-13.4")))
        .unwrap();

    let now = fixture.registered();
    assert_eq!(
        now.version, "b11574",
        "the version is the one that was tried"
    );
    assert_eq!(
        now.runtime_dir.as_deref(),
        Some(
            fixture
                .paths
                .runtimes
                .join("demo/b11574-cuda-13.4")
                .as_path()
        )
    );
    assert_eq!(now.ownership, RuntimeOwnership::Managed);
    assert_eq!(
        now.previous.len(),
        1,
        "the first build is kept for a rollback"
    );
    assert_eq!(
        now.previous[0].runtime_dir.as_deref(),
        first.runtime_dir.as_deref()
    );
    assert!(fixture.paths.runtimes.join("demo/b11574").is_dir());
    assert!(
        fixture
            .paths
            .runtimes
            .join("demo/b11574-cuda-13.4")
            .is_dir()
    );

    // The old build is a rollback away, and the switch can be undone and done again.
    let (value, _) = fixture
        .service
        .run_action(
            ProductAction::RollbackRuntime { id: "demo".into() },
            &fixture.job(),
        )
        .unwrap();
    assert_eq!(value["version"], "b11574");
    assert_eq!(
        fixture.registered().runtime_dir.as_deref(),
        first.runtime_dir.as_deref()
    );
}

#[test]
fn the_same_build_of_the_same_version_installed_again_replaces_the_registered_one() {
    let fixture = Fixture::new();
    fixture
        .install(&fixture.plan("b11574", Some("vulkan")))
        .unwrap();

    // A reinstall of the registered build swaps a fresh copy into its folder.
    fixture
        .install(&fixture.plan("b11574", Some("vulkan")))
        .unwrap();

    assert!(fixture.paths.runtimes.join("demo/b11574-vulkan").is_dir());
    assert!(fixture.registered().previous.is_empty());
}

#[test]
fn a_build_that_could_not_be_a_folder_name_is_refused_before_anything_is_made() {
    let fixture = Fixture::new();
    for variant in ["../escape", "a/b", "", "cuda 13", "x\0y"] {
        let error = fixture
            .install(&fixture.plan("b11574", Some(variant)))
            .unwrap_err();
        assert!(
            matches!(error, ProductError::Identifier(_)),
            "{variant:?}: {error}"
        );
    }
    assert!(
        !fixture.paths.runtimes.join("demo").exists(),
        "nothing was created for a refused plan"
    );
}

/// What the Engines facts say of the one registered build: where it runs and what to switch to.
fn compute_of_the_build(fixture: &Fixture) -> Option<crate::product::BuildCompute> {
    let facts = fixture.service.engine_facts().expect("the facts are read");
    facts
        .builds
        .into_iter()
        .find(|build| build.runtime_id == "demo")
        .expect("the build is registered")
        .compute
}

#[test]
fn after_a_roll_back_the_offer_is_to_go_back_and_installing_the_kept_build_returns_to_it() {
    let fixture = Fixture::new();
    fixture
        .install(&fixture.plan("b11574", Some("cpu")))
        .unwrap();
    fixture
        .install(&fixture.plan("b11574", Some("cuda-13.4")))
        .unwrap();
    let cuda = fixture.paths.runtimes.join("demo/b11574-cuda-13.4");
    // What the real archive holds: the backend library that makes the build the CUDA one.
    std::fs::write(cuda.join("libggml-cuda.so"), b"x").unwrap();
    fixture
        .service
        .run_action(
            ProductAction::RollbackRuntime { id: "demo".into() },
            &fixture.job(),
        )
        .unwrap();
    assert_eq!(
        fixture.registered().runtime_dir.as_deref(),
        Some(fixture.paths.runtimes.join("demo/b11574").as_path()),
        "the processor build is the registered one again"
    );

    // The row reads as a processor build on a PC with a card, and the build to switch to is the
    // revision that was kept: the offer is the roll back. The kept folder carries the key the
    // former pin gave the CUDA 13 build; the offer names it by the key the pin gives it now.
    let compute = compute_of_the_build(&fixture).expect("a reading");
    let offer = compute.switch.expect("the PC offers a build");
    assert_eq!((offer.variant.as_str(), offer.kept), ("cuda-13.5", true));

    // An install of the kept build (the engine's "Update" after a roll back asks for one) returns
    // to its folder like the roll back the offer stands for: nothing is left to offer, and the
    // processor build is the one kept now.
    fixture
        .install(&fixture.plan("b11574", Some("cuda-13.4")))
        .unwrap();
    assert_eq!(
        fixture.registered().runtime_dir.as_deref(),
        Some(cuda.as_path())
    );
    assert_eq!(
        fixture
            .registered()
            .previous
            .last()
            .and_then(|kept| kept.runtime_dir.clone()),
        Some(fixture.paths.runtimes.join("demo/b11574"))
    );
    assert_eq!(
        compute_of_the_build(&fixture),
        None,
        "a GPU build nobody asked says nothing"
    );
}

#[test]
fn the_update_after_a_roll_back_returns_to_the_kept_version_without_a_download() {
    let fixture = Fixture::new();
    fixture
        .install(&fixture.plan("b11960", Some("cuda-13.4")))
        .unwrap();
    fixture
        .install(&fixture.plan("b12359", Some("cuda-13.5")))
        .unwrap();
    fixture
        .service
        .run_action(
            ProductAction::RollbackRuntime { id: "demo".into() },
            &fixture.job(),
        )
        .unwrap();
    assert_eq!(fixture.registered().version, "b11960");

    // The update the Engines row offers now (the pinned version) is the kept folder: it was
    // refused with "the folder is in use" before; now it is that folder again.
    let (value, message) = fixture
        .service
        .install_runtime(
            &fixture.service.binding(),
            &fixture.plan("b12359", Some("cuda-13.5")),
            &fixture.job(),
        )
        .unwrap();
    assert_eq!(value["version"], "b12359");
    assert!(message.contains("nothing was downloaded"), "{message}");
    let now = fixture.registered();
    assert_eq!(
        now.runtime_dir.as_deref(),
        Some(
            fixture
                .paths
                .runtimes
                .join("demo/b12359-cuda-13.5")
                .as_path()
        )
    );
    assert_eq!(
        now.previous
            .iter()
            .map(|kept| kept.version.as_str())
            .collect::<Vec<_>>(),
        ["b11960"],
        "the old build is kept once for the next roll back"
    );
}
