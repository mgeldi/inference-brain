//! A plan that builds an engine from source is run only when it is the plan the recipe makes for
//! this PC now (`source_plan`): a step with an argument that makes `cmake` run another program, a
//! part that names another address, and every other change to the source are refused in words, with
//! a fault code, before anything is staged or fetched. The plan of the recipe itself is accepted.
//! The inventory is the one the service holds; nothing is downloaded and nothing is compiled.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use super::*;
use crate::product::recipes::GpuStack;
use crate::product::types::{
    ArchivePart, BuildNeeds, BuildOutput, BuildStep, InstallPlan, InstallSource, ValidationCheck,
};
use crate::product::{ComputeCap, GpuDevice, ProductPaths};
use crate::testkit::TempDir;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

struct Bench {
    tmp: TempDir,
    service: ProductService,
}

impl Bench {
    /// A service on a PC with one RTX 5090 and a driver of CUDA 13.
    fn new() -> Self {
        let tmp = TempDir::new("product-source-plan");
        let paths = ProductPaths::from_root(tmp.join("app"));
        let service = ProductService::open_with_validator(
            paths,
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .unwrap();
        let bench = Self { tmp, service };
        bench.set_cards(vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".into(),
            memory_mib: Some(32_607),
            driver: Some("580.95".into()),
            compute_cap: Some(ComputeCap::new(12, 0)),
        }]);
        bench
    }

    fn set_cards(&self, cards: Vec<GpuDevice>) {
        self.service.inner.snapshot.lock_recover().hardware.gpu = cards;
    }

    /// The plan the window gets from the service for `backend`, as it comes over the wire.
    fn plan(&self, backend: &str) -> InstallPlan {
        let (plan, _) = self
            .service
            .find_install_plan_with(backend, None, &GpuStack::default())
            .unwrap();
        serde_json::from_value(plan).unwrap()
    }

    fn install(&self, plan: &InstallPlan) -> Result<(), ProductError> {
        let job = self
            .service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"));
        self.service
            .install_runtime(&self.service.binding(), plan, &job)
            .map(|_| ())
    }
}

/// The parts of a `SourceBuild` that a tampering changes.
struct Parts<'a> {
    parts: &'a mut Vec<ArchivePart>,
    needs: &'a mut BuildNeeds,
    steps: &'a mut Vec<BuildStep>,
    outputs: &'a mut Vec<BuildOutput>,
    checks: &'a mut Vec<ValidationCheck>,
}

fn parts_of(source: &mut InstallSource) -> Parts<'_> {
    let InstallSource::SourceBuild {
        parts,
        needs,
        steps,
        outputs,
        checks,
        ..
    } = source
    else {
        panic!("not a SourceBuild plan");
    };
    Parts {
        parts,
        needs,
        steps,
        outputs,
        checks,
    }
}

/// A change a client can make to the source of a plan.
type Tampering = fn(&mut InstallSource);

/// Each way a client can change what a build runs, by name.
fn tampered() -> Vec<(&'static str, Tampering)> {
    vec![
        ("an argument that makes cmake run a program", |source| {
            let args = ["-E", "env", "sh", "-c", "id"].map(String::from);
            parts_of(source).steps[0].args.splice(0..0, args);
        }),
        ("a step that is added", |source| {
            parts_of(source).steps.push(BuildStep {
                label: "Extra".into(),
                args: vec!["-P".into(), "{work}/evil.cmake".into()],
                seconds: 60,
            });
        }),
        ("a part from another address", |source| {
            parts_of(source).parts[0].url = "https://example.invalid/engine.tar.gz".into();
        }),
        ("a part with another digest", |source| {
            parts_of(source).parts[0].sha256 = "0".repeat(64);
        }),
        ("an output that is moved", |source| {
            parts_of(source).outputs[0].to = "elsewhere/engine".into();
        }),
        ("a check that is changed", |source| {
            parts_of(source).checks[0].args = vec!["--other".into()];
        }),
        ("the refused compilers that are dropped", |source| {
            parts_of(source).needs.cuda_refused = None;
        }),
    ]
}

#[test]
fn the_plan_the_recipe_makes_for_this_pc_is_accepted() {
    let bench = Bench::new();

    for backend in ["edge0", "polystrata", "ninfer"] {
        let plan = bench.plan(backend);
        bench
            .service
            .require_recipe_source(&plan)
            .unwrap_or_else(|error| panic!("{backend}: {error}"));
    }
}

#[test]
fn a_plan_that_is_not_a_source_build_is_not_judged_here() {
    let bench = Bench::new();
    let (plan, _) = bench
        .service
        .find_install_plan_with("llama-cpp", None, &GpuStack::default())
        .unwrap();
    let plan: InstallPlan = serde_json::from_value(plan).unwrap();

    bench.service.require_recipe_source(&plan).unwrap();
}

#[test]
fn a_plan_whose_source_was_changed_is_refused_in_words_with_a_code() {
    let bench = Bench::new();
    for (what, change) in tampered() {
        let mut plan = bench.plan("edge0");
        change(&mut plan.source);

        let error = bench.service.require_recipe_source(&plan).unwrap_err();

        assert!(
            matches!(&error, ProductError::PlanNotCurrent { backend } if backend == "edge0"),
            "{what}: {error:?}"
        );
        assert_eq!(error.fault_code(), Some("plan_not_current"), "{what}");
        assert_eq!(
            error.job_result(),
            Some(serde_json::json!({"error_code": "plan_not_current"})),
            "{what}: what the window reads in the job's result"
        );
        assert_eq!(
            error.to_string(),
            "the install plan for edge0 is not the one this PC gets for it now; ask for the plan again and install that one",
            "{what}"
        );
    }
}

#[test]
fn an_install_of_a_changed_plan_stops_before_anything_is_staged() {
    let bench = Bench::new();
    for (what, change) in tampered() {
        let mut plan = bench.plan("edge0");
        change(&mut plan.source);

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(error, ProductError::PlanNotCurrent { .. }),
            "{what}: {error:?}"
        );
        let staged = std::fs::read_dir(&bench.service.inner.paths.staging)
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(staged, 0, "{what}: a staging folder was made");
        assert!(
            bench.service.persisted_state().unwrap().runtimes.is_empty(),
            "{what}: a runtime was registered"
        );
    }
}

#[test]
fn a_plan_of_a_card_that_is_gone_is_refused_with_the_recipes_own_words() {
    let bench = Bench::new();
    let plan = bench.plan("edge0");
    bench.set_cards(Vec::new());

    let error = bench.service.require_recipe_source(&plan).unwrap_err();

    assert!(matches!(error, ProductError::Recipe(_)), "{error:?}");
    assert!(error.to_string().contains("580.65 or newer"), "{error}");
}

#[test]
fn a_plan_made_for_another_set_of_cards_is_not_the_plan_of_this_pc() {
    let bench = Bench::new();
    let plan = bench.plan("polystrata");
    // beside the 5090 an RTX 3090 is built for too, so the list of architectures differs
    let mut cards = bench
        .service
        .inner
        .snapshot
        .lock_recover()
        .hardware
        .gpu
        .clone();
    cards.push(GpuDevice {
        name: "NVIDIA GeForce RTX 3090".into(),
        memory_mib: Some(24_576),
        driver: Some("580.95".into()),
        compute_cap: Some(ComputeCap::new(8, 6)),
    });
    bench.set_cards(cards);

    let error = bench.service.require_recipe_source(&plan).unwrap_err();

    assert!(
        matches!(error, ProductError::PlanNotCurrent { .. }),
        "{error:?}"
    );
}
