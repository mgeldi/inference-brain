//! The facts of the Engines screen against synthetic runtimes: files and fake readers in a
//! `TempDir`. No program is started, no network is read, and no test calls WSL.

use super::guided::{Distribution, WslError, WslReader};
use super::verification::{self, Reading};
use super::*;
use crate::backend_kind::engine::{EngineBuild, EngineFamily};
use crate::backend_kind::features::{BuildVerification, FeatureSet};
use crate::product::types::{GpuDevice, RuntimeOwnership};
use crate::testkit::TempDir;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A feed that counts how often one facts read opens it.
struct CountingFeed {
    opened: Arc<AtomicUsize>,
}

impl ReleaseFeed for CountingFeed {
    fn reads(&self) -> FeedReads<'_> {
        self.opened.fetch_add(1, Ordering::AcqRel);
        FeedReads::new(true, &[BackendKind::LlamaCpp], |_, _| None)
    }
}

/// A feed that names `version` as newer than everything, for the engines in `kinds`.
struct Newer {
    kinds: Vec<BackendKind>,
    version: &'static str,
}

impl ReleaseFeed for Newer {
    fn reads(&self) -> FeedReads<'_> {
        // The feed covers the engines it names, and the closure holds its own copy of them.
        let kinds = self.kinds.clone();
        let version = self.version;
        FeedReads::new(true, &self.kinds, move |kind, installed| {
            kinds.contains(&kind).then(|| NewerVersion {
                version: version.to_owned(),
                plan: plan_of(kind, &installed.id, version),
            })
        })
    }
}

/// The build llama.cpp's recipe installs: the pin, read from the recipe and never written here.
pub(super) fn pin() -> &'static str {
    tested_version(BackendKind::LlamaCpp, &ProductPlatform::Linux).expect("llama.cpp has a pin")
}

fn plan_of(kind: BackendKind, id: &str, version: &str) -> InstallPlan {
    InstallPlan {
        id: id.to_owned(),
        backend: kind.as_str().to_owned(),
        label: format!("{} {version}", kind.as_str()),
        version: version.to_owned(),
        platform: ProductPlatform::Linux,
        architecture: "x86_64".to_owned(),
        source: crate::product::InstallSource::PythonEnvironment {
            python: PathBuf::from("python3"),
            packages: vec![format!("{}=={version}", kind.as_str())],
            executable: PathBuf::from("bin/python"),
            lock: crate::product::recipes::python_lock::test_reference(),
        },
        validation_args: vec!["--version".to_owned()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

/// A reader that lists what it was handed, and counts the questions.
pub(super) struct ListedWsl(pub(super) Result<Vec<Distribution>, ()>);

impl WslReader for ListedWsl {
    fn distributions(&self) -> Result<Vec<Distribution>, WslError> {
        match &self.0 {
            Ok(list) => Ok(list.clone()),
            Err(()) => Err(WslError::Refused { code: Some(1) }),
        }
    }
}

fn sources(platform: ProductPlatform, feed: Box<dyn ReleaseFeed>) -> Sources {
    Sources::with(platform, feed, Box::new(ListedWsl(Ok(Vec::new()))))
}

fn registration(
    id: &str,
    kind: BackendKind,
    version: &str,
    ownership: RuntimeOwnership,
    program: PathBuf,
) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.to_owned(),
        backend: kind.as_str().to_owned(),
        label: id.to_owned(),
        version: version.to_owned(),
        program,
        runtime_dir: None,
        ownership,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// A `llama-server` that holds the option parser's marker: every rule of the spec reads it, finds
/// none of the optional features, and so the build is read in full.
fn llama_server(temp: &TempDir) -> PathBuf {
    temp.write("llama-server", b"usage: llama-server --ctx-size N\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = temp.join("llama-server");
        let mut permissions = std::fs::metadata(&path).expect("the program").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("make it executable");
    }
    temp.join("llama-server")
}

fn build_named<'a>(facts: &'a EngineFacts, id: &str) -> &'a EngineBuildFact {
    facts
        .builds
        .iter()
        .find(|build| build.runtime_id == id)
        .unwrap_or_else(|| panic!("no fact for {id}"))
}

fn backend_named(facts: &EngineFacts, kind: BackendKind) -> &EngineBackendFact {
    facts
        .backends
        .iter()
        .find(|backend| backend.backend == kind.as_str())
        .unwrap_or_else(|| panic!("no fact for {}", kind.as_str()))
}

// --- how far a build is known ----------------------------------------------------------------------

#[test]
fn a_readable_build_at_the_tried_version_is_tested_only_when_the_product_installed_it() {
    let temp = TempDir::new("engine-facts-tested");
    let program = llama_server(&temp);
    let sources = sources(ProductPlatform::Linux, Box::new(NoFeed));
    let facts = sources.facts(
        &[
            registration(
                "managed",
                BackendKind::LlamaCpp,
                pin(),
                RuntimeOwnership::Managed,
                program.clone(),
            ),
            registration(
                "newer",
                BackendKind::LlamaCpp,
                "b99999",
                RuntimeOwnership::Managed,
                program.clone(),
            ),
            registration(
                "adopted",
                BackendKind::LlamaCpp,
                pin(),
                RuntimeOwnership::Adopted,
                program,
            ),
        ],
        &HardwareInventory::default(),
        false,
    );
    assert_eq!(
        build_named(&facts, "managed").verification,
        Verification::Tested
    );
    assert_eq!(
        build_named(&facts, "newer").verification,
        Verification::Untested,
        "a version that is not the tried one"
    );
    assert_eq!(
        build_named(&facts, "adopted").verification,
        Verification::Unverified,
        "the version of an adopted build is the person's word"
    );
    for id in ["managed", "newer", "adopted"] {
        assert_eq!(
            build_named(&facts, id).pinned_version.as_deref(),
            Some(pin()),
            "{id}: the pin of the engine"
        );
    }
}

#[test]
fn a_build_that_cannot_be_read_is_unverified_and_a_missing_program_is_broken() {
    let temp = TempDir::new("engine-facts-missing");
    let gone = temp.join("runtimes/llama-cpp/llama-server");
    let facts = sources(ProductPlatform::Linux, Box::new(NoFeed)).facts(
        &[registration(
            "lost",
            BackendKind::LlamaCpp,
            "b11574",
            RuntimeOwnership::Managed,
            gone.clone(),
        )],
        &HardwareInventory::default(),
        false,
    );
    let lost = build_named(&facts, "lost");
    assert_eq!(lost.verification, Verification::Unverified);
    assert_eq!(
        lost.health,
        BuildHealth::Broken {
            code: RepairCode::ProgramMissing,
            subject: gone.display().to_string(),
        }
    );
}

#[cfg(unix)]
#[test]
fn a_program_that_is_there_and_runs_is_healthy_and_one_that_cannot_run_is_not() {
    let temp = TempDir::new("engine-facts-health");
    let runs = llama_server(&temp);
    temp.write("plain.txt", b"not a program");
    let facts = sources(ProductPlatform::Linux, Box::new(NoFeed)).facts(
        &[
            registration(
                "runs",
                BackendKind::LlamaCpp,
                "b11574",
                RuntimeOwnership::Managed,
                runs,
            ),
            registration(
                "plain",
                BackendKind::LlamaCpp,
                "b11574",
                RuntimeOwnership::Adopted,
                temp.join("plain.txt"),
            ),
        ],
        &HardwareInventory::default(),
        false,
    );
    assert_eq!(build_named(&facts, "runs").health, BuildHealth::Ok);
    assert!(matches!(
        build_named(&facts, "plain").health,
        BuildHealth::Broken {
            code: RepairCode::ProgramMissing,
            ..
        }
    ));
}

/// A reading of the daemon's, as the table sees it.
fn read_as(verification: BuildVerification, version: Option<&str>) -> EngineBuild {
    EngineBuild {
        family: EngineFamily::LlamaCpp,
        variant: None,
        version: version.map(str::to_owned),
        features: FeatureSet::default(),
        verification,
    }
}

/// One row of the table of verdicts: what the files said, what the spec declares, who installed the
/// build, the version the files gave and the registration states, and the versions tried.
struct Case {
    read: BuildVerification,
    rules: bool,
    managed: bool,
    probed: Option<&'static str>,
    registered: &'static str,
    tried: &'static [&'static str],
    expected: Verification,
}

/// A row of the table, in the order of [`Case`]'s fields.
macro_rules! case {
    ($read:expr, $rules:expr, $managed:expr, $probed:expr, $registered:expr, $tried:expr, $expected:expr $(,)?) => {
        Case {
            read: $read,
            rules: $rules,
            managed: $managed,
            probed: $probed,
            registered: $registered,
            tried: $tried,
            expected: $expected,
        }
    };
}

#[test]
fn the_verdict_follows_the_reading_and_the_tried_versions() {
    use BuildVerification::{Untested, Unverified, Verified};
    use Verification as V;
    let table = [
        case!(Untested, true, true, None, "b1", &["b1"], V::Untested),
        case!(Unverified, true, true, None, "b1", &["b1"], V::Unverified),
        case!(Verified, true, true, None, "b1", &["b1"], V::Tested),
        case!(Verified, true, false, None, "b1", &["b1"], V::Unverified),
        case!(Verified, true, false, Some("b1"), "b1", &["b1"], V::Tested),
        case!(
            Verified,
            true,
            false,
            Some("b2"),
            "b1",
            &["b1"],
            V::Untested,
        ),
        case!(Verified, true, true, None, "b2", &["b1"], V::Untested),
        case!(Verified, true, true, None, "b1", &[], V::Untested),
        case!(
            Unverified,
            false,
            true,
            None,
            "0.29.0",
            &["0.29.0"],
            V::Tested,
        ),
        case!(
            Unverified,
            false,
            false,
            None,
            "0.29.0",
            &["0.29.0"],
            V::Unverified,
        ),
        case!(
            Unverified,
            false,
            true,
            None,
            "0.28.0",
            &["0.29.0"],
            V::Untested,
        ),
        case!(
            Unverified,
            false,
            false,
            None,
            "0.28.0",
            &["0.29.0"],
            V::Untested,
        ),
        case!(Unverified, false, true, None, "0.7.0", &[], V::Unverified),
        case!(Unverified, false, false, None, "0.7.0", &[], V::Unverified),
    ];
    for row in table {
        let build = read_as(row.read, row.probed);
        let verdict = verification::of(&Reading {
            build: &build,
            rules: row.rules,
            managed: row.managed,
            version: row.registered,
            tried: row.tried,
            pinned_install: false,
        });
        assert_eq!(
            verdict, row.expected,
            "{:?}, rules {}, managed {}, probed {:?}, registered {}, tried {:?}",
            row.read, row.rules, row.managed, row.probed, row.registered, row.tried
        );
    }
}

#[test]
fn the_pin_the_product_installed_is_never_untested_where_no_version_was_tried() {
    // PolyStrata 0.1.45-poly.7, installed by the product's own button as the version it
    // pins, read "Untested · nobody verified it" on Windows, where no engine but llama.cpp has a
    // qualified model launch and so no tried version.
    let build = read_as(BuildVerification::Verified, None);
    let reading = |pinned_install| Reading {
        build: &build,
        rules: true,
        managed: true,
        version: "0.1.45-poly.7",
        tried: &[],
        pinned_install,
    };
    assert_eq!(verification::of(&reading(true)), Verification::Unverified);
    assert_eq!(verification::of(&reading(false)), Verification::Untested);
    // A reading that says untested still wins: the pin is no proof against the build's own files.
    let untested = read_as(BuildVerification::Untested, None);
    let read_untested = Reading {
        build: &untested,
        ..reading(true)
    };
    assert_eq!(verification::of(&read_untested), Verification::Untested);
}

#[test]
fn a_build_has_answered_here_once_a_model_of_it_holds_output_in_the_speed_history() {
    // "whether a model runs with this engine here was not confirmed" stood after models
    // had answered on it. The catalog row ties a model of the history to its runtime.
    let row = |key: &str, runtime: &str| -> crate::product::ModelSummary {
        serde_json::from_value(serde_json::json!({
            "key": key, "display_name": key, "backend": "polystrata", "runtime_id": runtime,
            "artifact": "m.gguf", "model_ref": null, "context": 4096, "available": true,
            "fields": {}
        }))
        .expect("a row")
    };
    let models = [row("qwen", "polystrata"), row("other", "ninfer")];
    let answered = super::answered_runtimes(&models, ["qwen", "gone"].into_iter());
    assert_eq!(answered.into_iter().collect::<Vec<_>>(), ["polystrata"]);
    assert!(super::answered_runtimes(&models, std::iter::empty()).is_empty());
}

#[test]
fn a_model_answered_when_its_requests_reported_output_or_the_port_counted_it() {
    // FreeToken gives no decode timings, only the output its requests report, and
    // vLLM gives no request figures at all; the public port counts the output of both.
    let profile =
        |model: &str, decode: u64, reported: u64| crate::model_history::ModelProfileHistory {
            model: model.into(),
            profile_id: "p".into(),
            label: "l".into(),
            history: crate::model_history::HistoryView {
                prompt_tps: None,
                decode_tps: None,
                prompt_tokens: 0,
                decode_tokens: decode,
                prompt_seconds: 0.0,
                decode_seconds: 0.0,
                sessions: 1,
                last_used_ms: None,
                electricity: crate::electricity::ElectricityTotals {
                    reported_output_tokens: reported,
                    ..Default::default()
                },
            },
            peak_vram_mib: None,
        };
    let profiles = [
        profile("swift", 40, 0),
        profile("freetoken-qwen", 0, 47),
        profile("never", 0, 0),
    ];
    let mut status = crate::protocol::status::StatusDto::default();
    status.request_telemetry.model = Some("vllm-qwen".into());
    status.request_telemetry.gateway.completion_tokens = 12;

    let answered = super::answered_models(&profiles, Some(&status));

    assert_eq!(
        answered.into_iter().collect::<Vec<_>>(),
        ["freetoken-qwen", "swift", "vllm-qwen"]
    );
    status.request_telemetry.gateway.completion_tokens = 0;
    assert!(!super::answered_models(&profiles, Some(&status)).contains("vllm-qwen"));
}

#[test]
fn the_tried_versions_are_the_pin_and_what_the_spec_qualifies() {
    assert_eq!(
        verification::tried(BackendKind::LlamaCpp, Some(pin())),
        [pin()]
    );
    assert_eq!(
        verification::tried(BackendKind::Strata, None),
        BackendKind::Strata.spec().qualified_versions
    );
    assert!(verification::tried(BackendKind::NInfer, None).is_empty());
}

#[test]
fn a_registration_of_a_backend_this_build_does_not_know_has_no_fact() {
    let mut odd = registration(
        "odd",
        BackendKind::LlamaCpp,
        "1",
        RuntimeOwnership::Adopted,
        PathBuf::from("odd"),
    );
    odd.backend = "something-new".to_owned();
    let facts = sources(ProductPlatform::Linux, Box::new(NoFeed)).facts(
        &[odd],
        &HardwareInventory::default(),
        false,
    );
    assert!(facts.builds.is_empty(), "{:?}", facts.builds);
    assert_eq!(facts.backends.len(), BackendKind::ALL.len());
}

// --- the engines -------------------------------------------------------------------------------------

#[test]
fn every_engine_states_the_version_its_recipe_pins_on_this_system() {
    let hardware = HardwareInventory::default();
    let linux = sources(ProductPlatform::Linux, Box::new(NoFeed)).facts(&[], &hardware, false);
    let windows = sources(ProductPlatform::Windows, Box::new(NoFeed)).facts(&[], &hardware, false);
    let pins = |facts: &EngineFacts| {
        BackendKind::ALL
            .into_iter()
            .map(|kind| {
                (
                    kind.as_str(),
                    backend_named(facts, kind)
                        .pinned_version
                        .as_deref()
                        .map(str::to_owned),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pins(&linux),
        [
            ("llama-cpp", Some(pin().to_owned())),
            ("vllm", Some("0.35.0".to_owned())),
            ("ninfer", Some("06013e6".to_owned())),
            ("freetoken", Some("0.2.5".to_owned())),
            ("strata", Some("0.1.84".to_owned())),
            ("polystrata", Some("0.2.20-poly.16".to_owned())),
            ("edge0", Some("0.3.2".to_owned())),
            ("basalt", Some("0.10.0".to_owned())),
        ]
    );
    assert_eq!(
        pins(&windows),
        [
            ("llama-cpp", Some(pin().to_owned())),
            ("vllm", Some("0.34.0".to_owned())),
            ("ninfer", Some("0.9.1".to_owned())),
            ("freetoken", Some("0.2.5+g8a920adc1".to_owned())),
            ("strata", Some("0.1.84".to_owned())),
            ("polystrata", Some("0.2.20-poly.16".to_owned())),
            ("edge0", Some("0.3.1".to_owned())),
            ("basalt", Some("0.10.0".to_owned())),
        ]
    );
    assert!(
        linux
            .backends
            .iter()
            .all(|backend| backend.guided.is_none() && backend.runs_on.is_empty())
    );
}

// --- the offers --------------------------------------------------------------------------------------

#[test]
fn offers_are_listed_only_while_the_setting_is_on_and_only_for_a_managed_build() {
    let temp = TempDir::new("engine-facts-offers");
    let program = llama_server(&temp);
    let runtimes = [
        registration(
            "managed",
            BackendKind::LlamaCpp,
            "b11574",
            RuntimeOwnership::Managed,
            program.clone(),
        ),
        registration(
            "adopted",
            BackendKind::LlamaCpp,
            "b11574",
            RuntimeOwnership::Adopted,
            program,
        ),
    ];
    let feed = || {
        Box::new(Newer {
            kinds: vec![BackendKind::LlamaCpp],
            version: "b11600",
        })
    };
    let hardware = HardwareInventory::default();
    let off = sources(ProductPlatform::Linux, feed()).facts(&runtimes, &hardware, false);
    assert!(!off.offers_enabled);
    assert!(off.offers_available, "a feed exists");
    assert!(
        off.builds.iter().all(|build| build.newer.is_none()),
        "off: no offer"
    );

    let on = sources(ProductPlatform::Linux, feed()).facts(&runtimes, &hardware, true);
    assert!(on.offers_enabled);
    let offer = build_named(&on, "managed")
        .newer
        .as_ref()
        .expect("an offer");
    assert_eq!(offer.version, "b11600");
    assert_eq!(offer.plan.version, "b11600");
    assert_eq!(
        offer.plan.id, "managed",
        "the plan replaces the registration it was offered for"
    );
    assert!(
        build_named(&on, "adopted").newer.is_none(),
        "nothing is offered over a build that is the owner's"
    );
}

#[test]
fn every_engine_says_whether_the_feed_covers_it() {
    let temp = TempDir::new("engine-facts-sources");
    let runtimes = [registration(
        "managed",
        BackendKind::LlamaCpp,
        "b11574",
        RuntimeOwnership::Managed,
        llama_server(&temp),
    )];
    let feed = || {
        Box::new(Newer {
            kinds: vec![BackendKind::LlamaCpp],
            version: "b11600",
        })
    };
    let facts = sources(ProductPlatform::Linux, feed()).facts(
        &runtimes,
        &HardwareInventory::default(),
        true,
    );
    let source_of = |backend: &str| {
        facts
            .backends
            .iter()
            .find(|entry| entry.backend == backend)
            .expect("the engine")
            .newer_source
    };
    // The window has to tell "nothing newer" from "nothing was looked up for this engine": only the
    // engine the feed covers may be answered with the first.
    assert!(source_of("llama-cpp"), "the feed covers llama.cpp");
    assert!(!source_of("basalt"), "no feed covers Basalt");
    assert!(!source_of("vllm"), "no feed covers vLLM");
}

#[test]
fn a_system_with_no_checked_document_offers_nothing_however_the_setting_stands() {
    let temp = TempDir::new("engine-facts-nofeed");
    let runtimes = [registration(
        "managed",
        BackendKind::LlamaCpp,
        "b11574",
        RuntimeOwnership::Managed,
        llama_server(&temp),
    )];
    let paths = ProductPaths::from_root(temp.join("root"));
    let facts = Sources::system(&paths).facts(&runtimes, &HardwareInventory::default(), true);
    assert!(facts.offers_enabled, "the setting is the person's");
    // C1: `offers_available` is the product's rule — llama.cpp installs here — and not the fact
    // that a check has answered. A window that hides the switch until a document exists could
    // never get one, because only the switch lets a check run.
    assert_eq!(
        facts.offers_available,
        crate::product::recipes::llama_installable(
            &ProductPlatform::current(),
            std::env::consts::ARCH
        ),
        "where this product installs llama.cpp, the switch has a feed behind it"
    );
    assert!(
        build_named(&facts, "managed").newer.is_none(),
        "and there is no offer before the first check wrote a document"
    );
}

#[test]
fn one_facts_read_opens_the_feed_once_however_many_builds_it_answers() {
    let temp = TempDir::new("engine-facts-feed-once");
    let opened = Arc::new(AtomicUsize::new(0));
    let runtimes: Vec<RuntimeRegistration> = ["a", "b", "c"]
        .into_iter()
        .map(|id| {
            registration(
                id,
                BackendKind::LlamaCpp,
                "b11574",
                RuntimeOwnership::Managed,
                llama_server(&temp),
            )
        })
        .collect();
    let feed = CountingFeed {
        opened: Arc::clone(&opened),
    };
    let sources = Sources::with(
        ProductPlatform::Linux,
        Box::new(feed),
        Box::new(ListedWsl(Ok(Vec::new()))),
    );
    let facts = sources.facts(&runtimes, &HardwareInventory::default(), true);
    assert_eq!(facts.builds.len(), 3, "three builds answered");
    assert_eq!(
        opened.load(Ordering::Acquire),
        1,
        "the feed is opened once per facts read, not once per build"
    );
}

// --- the guided route ---------------------------------------------------------------------------------

fn card() -> HardwareInventory {
    HardwareInventory {
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".to_owned(),
            memory_mib: Some(32_768),
            driver: Some("581.42".to_owned()),
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    }
}

#[test]
fn only_vllm_on_windows_has_a_route_and_it_runs_in_wsl2() {
    let wsl = ListedWsl(Ok(vec![Distribution {
        name: "Ubuntu-24.04".to_owned(),
        version: 2,
    }]));
    let windows = Sources::with(ProductPlatform::Windows, Box::new(NoFeed), Box::new(wsl));
    let facts = windows.facts(&[], &card(), false);
    let vllm = backend_named(&facts, BackendKind::Vllm);
    assert_eq!(vllm.runs_on, ["CUDA 13.2"]);
    let guided = vllm.guided.as_ref().expect("a route");
    assert_eq!(guided.command.as_deref(), Some("pip install vllm==0.35.0"));
    // The route installs the Linux build in WSL2 and names that build’s version.
    assert_eq!(guided.version.as_deref(), Some("0.35.0"));
    assert_eq!(vllm.pinned_version.as_deref(), Some("0.34.0"));
    let seen: Vec<(StepId, bool, Option<&str>)> = guided
        .steps
        .iter()
        .map(|step| (step.id, step.done, step.found.as_deref()))
        .collect();
    assert_eq!(
        seen,
        [
            (StepId::Wsl, true, Some("WSL 2 with Ubuntu-24.04")),
            (StepId::Gpu, false, None),
            (StepId::Install, false, None),
            (StepId::Check, false, None),
        ]
    );
    for kind in BackendKind::ALL
        .into_iter()
        .filter(|kind| *kind != BackendKind::Vllm)
    {
        let fact = backend_named(&facts, kind);
        assert!(
            fact.guided.is_none() && fact.runs_on.is_empty(),
            "{}",
            kind.as_str()
        );
    }
}

#[test]
fn on_linux_the_route_is_absent_and_wsl_is_never_asked() {
    struct Forbidden;
    impl WslReader for Forbidden {
        fn distributions(&self) -> Result<Vec<Distribution>, WslError> {
            panic!("WSL is asked on a system that has none");
        }
    }
    let linux = Sources::with(
        ProductPlatform::Linux,
        Box::new(NoFeed),
        Box::new(Forbidden),
    );
    let facts = linux.facts(&[], &card(), false);
    assert!(
        facts
            .backends
            .iter()
            .all(|backend| backend.guided.is_none())
    );
}
