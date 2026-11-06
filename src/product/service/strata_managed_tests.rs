//! Strata's install recipe against the shape of the real v0.2.11 release, and a launch from what it
//! installs (T-09Z1, Z1-4 and Z1-5). The archives are the synthetic copy of the release's layout
//! (`archive::strata_layout_tests`: no top folder, the interpreter stub, the terminfo links, the
//! engine's nine files) served by loopback servers; the plan is the **recipe's own**, with only
//! its URLs and digests pointed at those servers and the C++ runtime check of the test host left
//! out, so that its parts, destinations, required files and checks are what runs.
//!
//! What this shows: the recipe installs the layout as a managed runtime in the folder of its build;
//! the adapter's member checks pass on it (`validate_launch`: the runtime folder, the engine, the
//! expert profile, the pack and the MTP folder); the doctor renders the launch from the managed
//! program and runtime folder; and `prompt_cache_writeback` ends in its stated reason, because a
//! release bundle holds no engine sources to match the qualified serializer by. It is synthetic
//! verification: no engine of the release is started here and no model is loaded.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use super::multi_archive_tests::{Fixture, Release, names};
use crate::backend_kind::BackendKind;
use crate::backend_kind::artifacts::{STRATA_MTP_FILES, STRATA_PACK_FILES, STRATA_TOKENIZER_FILES};
use crate::backend_kind::features::FeatureState;
use crate::backend_kind::strata_knobs::{ENGINE_BUILD, STAGED_CAPTURE};
use crate::backends::builds::{EngineBuilds, evaluate};
use crate::config::{BackendRuntime, Config, PromptCacheSettings, parse_config};
use crate::launch::LaunchRequest;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::product::recipes::{self, TestPc};
use crate::product::{ComputeCap, GpuDevice, HardwareInventory, InstallPlan, InstallSource};
use crate::product::{ProductPlatform, RuntimeOwnership};
use crate::prompt_cache::{CacheError, StagingError, prepare, prepare_writeback};
use crate::testkit::TempDir;
use crate::testkit::backend::cache_dir_settings;
use std::path::{Path, PathBuf};

/// The folder the recipe installs the CUDA 13 build into.
const FOLDER: &str = "0.1.57-cuda13";

/// The recipe's plan for the machine the recipe was written on (an RTX 5090, driver 615.78, compute
/// capability 12.0), pointed at the synthetic release.
fn recipe_plan(release: &Release) -> InstallPlan {
    let pc = TestPc {
        hardware: HardwareInventory {
            gpu: vec![GpuDevice {
                name: "NVIDIA GeForce RTX 5090".into(),
                memory_mib: Some(32_768),
                driver: Some("615.78.08".into()),
                compute_cap: Some(ComputeCap::new(12, 0)),
            }],
            ..HardwareInventory::default()
        },
        ..TestPc::default()
    };
    let mut plan = recipes::find_on(
        ProductPlatform::Linux,
        "x86_64",
        "strata",
        None,
        &pc.facts(),
    )
    .expect("the recipe has a plan for a PC with this card");
    let InstallSource::Archives {
        parts,
        system_requirements,
        ..
    } = &mut plan.source
    else {
        panic!("Strata installs from several archives");
    };
    let served = [
        (release.control.url(), release.digests[0].clone()),
        (release.engine.url(), release.digests[1].clone()),
    ];
    for (part, (url, digest)) in parts.iter_mut().zip(served) {
        part.url = url;
        part.sha256 = digest;
    }
    // What the test host's libstdc++ defines is not under test (`glibcxx_tests`), and the real
    // release's sizes stay: the synthetic archives are far below them.
    system_requirements.clear();
    plan
}

/// The synthetic release installed by the recipe, and a catalog that runs a model on it.
struct Managed {
    fixture: Fixture,
    root: PathBuf,
    config_path: PathBuf,
    config: Config,
}

impl Managed {
    fn install() -> Self {
        let fixture = Fixture::new();
        let release = Release::new("recipe");
        fixture.install(&recipe_plan(&release)).unwrap();
        let root = fixture.version_root(FOLDER);
        let registered = fixture.state().runtimes.remove(0);
        let models = fixture.tmp.join("models");
        fixture
            .tmp
            .write("models/strata/model-00001-of-00002.gguf", b"gguf");
        fixture
            .tmp
            .write("models/strata/model-00002-of-00002.gguf", b"gguf");
        let (pack, mtp) = prepared_model(&fixture.tmp);
        let text = format!(
            r#"
[settings]
default_model = "managed"
fallback_model = "managed"
default_preset = "balanced"
default_port = 18081
model_dir = {models:?}
prompt_cache = true
prompt_cache_writeback = true
prompt_cache_max_entries = 1
{cache}
[backends.strata]
kind = "strata"
program = {program:?}
runtime_dir = {runtime:?}

[presets.balanced]
args = []

[[models]]
key = "managed"
file = "strata/model-00001-of-00002.gguf"
alias = "managed"
purpose = "test"
context = 262144
quant = "backend-defined"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
hint = "synthetic"
args = ["--pack", {pack:?}, "--mtp", {mtp:?}, "--kv", "int8", "--spec", "4"]
"#,
            cache = cache_dir_settings(&fixture.tmp),
            program = registered.program,
            runtime = root,
        );
        let config = parse_config(&text).unwrap();
        Self {
            config_path: fixture.tmp.join("catalog.toml"),
            fixture,
            root,
            config,
        }
    }

    /// The launch of the model with the default preset, as the doctor and a start resolve it.
    fn plan(&self, role: LaunchRole) -> LaunchPlan {
        let request = LaunchRequest {
            model: "managed".into(),
            preset: "balanced".into(),
            port: None,
            extra_args: Vec::new(),
        };
        LaunchPlan::resolve(&self.config, &EngineBuilds::static_only(), &request, role)
            .expect("the managed layout renders a launch")
    }
}

/// A pack and an MTP folder with the members the adapter requires, under `tmp`.
fn prepared_model(tmp: &TempDir) -> (PathBuf, PathBuf) {
    for file in STRATA_PACK_FILES {
        tmp.write(format!("prepared/pack/{file}"), b"pack");
    }
    for file in STRATA_TOKENIZER_FILES {
        tmp.write(format!("prepared/pack/tokenizer/{file}"), b"tokenizer");
    }
    for file in STRATA_MTP_FILES {
        tmp.write(format!("prepared/mtp/{file}"), b"mtp");
    }
    (tmp.join("prepared/pack"), tmp.join("prepared/mtp"))
}

#[test]
fn the_recipe_installs_the_release_layout_in_the_folder_of_its_build_and_registers_it_managed() {
    let managed = Managed::install();
    let fixture = &managed.fixture;

    assert_eq!(
        names(&fixture.paths.runtimes.join("strata")),
        [FOLDER],
        "the folder carries the build, beside which a second one would sit"
    );
    assert!(names(&fixture.paths.staging).is_empty());
    for member in [
        "bin/strata",
        "serve/server.py",
        "data/expert-profile.bin",
        "engine/strata",
        "engine/strata-vision",
        "engine/BUILD.json",
        "python/bin/python3",
    ] {
        assert!(managed.root.join(member).is_file(), "{member}");
    }
    let registered = fixture.state().runtimes.remove(0);
    assert_eq!(registered.ownership, RuntimeOwnership::Managed);
    assert_eq!(registered.id, "strata");
    assert_eq!(registered.version, "0.1.57");
    assert_eq!(registered.program, managed.root.join("python/bin/python3"));
    assert_eq!(
        registered.runtime_dir.as_deref(),
        Some(managed.root.as_path())
    );
    let record = std::fs::read_to_string(managed.root.join("engine/BUILD.json")).unwrap();
    let record: serde_json::Value = serde_json::from_str(&record).unwrap();
    assert_eq!(
        record["version"], registered.version,
        "the version the plan registers is the one the engine's own build record states"
    );
}

#[test]
fn a_launch_from_the_managed_layout_passes_the_adapters_member_checks() {
    let managed = Managed::install();
    let plan = managed.plan(LaunchRole::Primary);

    plan.check(&managed.config)
        .expect("the layout of the release satisfies the Strata artifact table");

    let command = plan.command();
    let at = |relative: &str| managed.root.join(relative).display().to_string();
    let value_of = |option: &str| {
        let position = command.args.iter().position(|arg| arg == option);
        position
            .and_then(|index| command.args.get(index + 1))
            .cloned()
    };
    assert_eq!(command.program, managed.root.join("python/bin/python3"));
    assert_eq!(
        value_of("--runtime-dir"),
        Some(managed.root.display().to_string())
    );
    assert_eq!(value_of("--server-script"), Some(at("serve/server.py")));
    assert_eq!(value_of("--engine-exe"), Some(at("engine/strata")));
    assert_eq!(
        value_of("--expert-profile"),
        Some(at("data/expert-profile.bin"))
    );
}

#[test]
fn a_file_missing_from_the_managed_layout_is_named_by_the_member_check() {
    let managed = Managed::install();
    let plan = managed.plan(LaunchRole::Preview);
    plan.check(&managed.config).unwrap();

    for relative in [
        "engine/strata",
        "serve/server.py",
        "data/expert-profile.bin",
    ] {
        let path = managed.root.join(relative);
        let kept = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        let refusal = plan.check(&managed.config).unwrap_err().to_string();

        assert!(refusal.contains(relative), "{relative}: {refusal}");
        std::fs::write(&path, kept).unwrap();
        make_owner_executable(&path);
    }
    plan.check(&managed.config).unwrap();
}

/// `engine/strata` is a program: a file put back must be one again.
fn make_owner_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn the_doctor_renders_the_launch_from_the_managed_program_and_runtime_folder() {
    let managed = Managed::install();

    let text = crate::doctor::report(
        &managed.config_path,
        &managed.config,
        &[],
        &crate::doctor::DaemonPlaces::of_testkit(),
    )
    .unwrap_or_else(|error| panic!("the doctor refused the managed layout: {error}"));

    let program = managed.root.join("python/bin/python3");
    let runtime_line = format!(
        "BACKEND_RUNTIME id=strata kind=strata program={} executable=true",
        program.display()
    );
    assert!(text.contains(&runtime_line), "{text}");
    assert!(
        text.contains("backend_program=")
            && text.contains(&format!("backend_program={}", program.display())),
        "{text}"
    );
    assert!(
        text.contains("model managed backend=strata runtime=strata"),
        "{text}"
    );
    assert!(text.contains("required_launches_valid=true"), "{text}");
}

#[test]
fn the_build_record_names_the_version_and_the_staged_capture_has_no_sources_to_match() {
    let managed = Managed::install();
    let spec = BackendKind::Strata.spec();
    let mut runtime =
        BackendRuntime::declared(BackendKind::Strata, managed.root.join("python/bin/python3"));
    runtime.runtime_dir = Some(managed.root);

    let build = evaluate(spec.rule(ENGINE_BUILD).unwrap(), &runtime);
    let capture = evaluate(spec.rule(STAGED_CAPTURE).unwrap(), &runtime);

    assert_eq!(build.state, FeatureState::Present);
    assert_eq!(build.version.as_deref(), Some("0.1.57"));
    // A release bundle holds no `include/` or `src/` of the engine: the five sources are not
    // there to be read, so the rule is not judged at all (and never matches).
    assert_ne!(capture.state, FeatureState::Present);
    assert_eq!(capture.state, FeatureState::Unknown);
}

#[test]
fn prompt_cache_writeback_on_a_managed_runtime_keeps_the_synchronous_save_and_says_why() {
    let managed = Managed::install();
    let plan = managed.plan(LaunchRole::Primary);
    let args = &plan.command().args;
    // The launch is one the staging would otherwise take: INT8 KV, four speculative tokens, one
    // parent entry and a context within the bound; only the checkout can decline it.
    for (option, value) in [("--kv", "int8"), ("--spec", "4")] {
        let position = args.iter().position(|arg| arg == option).unwrap();
        assert_eq!(args[position + 1], value, "{option}");
    }
    let settings: PromptCacheSettings = managed.config.prompt_cache_settings();
    assert_eq!(settings.max_entries, 1);
    let mut launch = prepare(settings, &plan);
    let stage_root = managed.config.settings.prompt_cache_stage_dir;

    let declined = prepare_writeback(&mut launch, plan.command(), &stage_root)
        .expect_err("a release bundle holds none of the sources the staging is qualified for");

    assert!(
        matches!(
            declined,
            CacheError::Staging(StagingError::SerializerRevision)
        ),
        "{declined}"
    );
    assert_eq!(
        declined.to_string(),
        "unqualified Strata serializer revision; keeping synchronous SAVE"
    );
    assert!(!launch.stages_writeback());
    assert!(
        !stage_root.exists(),
        "nothing is made for a launch that is declined"
    );
}
