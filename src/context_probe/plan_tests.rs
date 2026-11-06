//! The probe's launches resolve through the launch plan: the check that gates a start is the
//! plan's one check, and each case is a `Probe` plan whose context is a request argument.
use super::runner::probe_case_plan;
use super::*;
use crate::backend_kind::BackendKind;
use crate::launch::plan::{LaunchRole, PlanStage};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use crate::testkit::backend::config_with_fake_server;

const MODEL: &str = "dense-test";

fn catalog(temp: &TempDir) -> Config {
    config_with_fake_server(temp, "#!/usr/bin/env bash\nsleep 1\n")
}

fn start_request() -> ProbeRequest {
    ProbeRequest {
        model: MODEL.to_string(),
        preset: "balanced".to_string(),
        profile: Some(ProbeProfile::Quick),
    }
}

fn job() -> ProbeJob {
    ProbeJob {
        id: 1,
        model: MODEL.to_string(),
        preset: "balanced".to_string(),
        profile: ProbeProfile::Quick,
        output_dir: PathBuf::from("out"),
    }
}

fn artifact(config: &Config) -> PathBuf {
    let model = config.model(MODEL).unwrap();
    config.settings.model_dir.join(&model.file)
}

fn program(config: &Config) -> PathBuf {
    config
        .backend_runtime(config.model(MODEL).unwrap())
        .unwrap()
        .program
        .clone()
}

fn refusal(config: &Config) -> String {
    preflight_probe_start(config, &start_request(), None, &EngineBuilds::static_only())
        .unwrap_err()
        .to_string()
}

/// A start runs the plan's check once, and the refusals read as they did when the probe checked
/// the artifact, the program and the arguments one after the other.
#[test]
fn probe_start_runs_one_check_and_keeps_the_error_texts() {
    let temp = TempDir::new("probe-plan");
    let config = catalog(&temp);
    preflight_probe_start(
        &config,
        &start_request(),
        None,
        &EngineBuilds::static_only(),
    )
    .expect("an intact catalog starts");

    let mut unknown_preset = start_request();
    unknown_preset.preset = "missing".to_string();
    assert_eq!(
        preflight_probe_start(&config, &unknown_preset, None, &EngineBuilds::static_only())
            .unwrap_err()
            .to_string(),
        "unknown preset: missing"
    );

    std::fs::remove_file(artifact(&config)).unwrap();
    assert_eq!(
        refusal(&config),
        format!("model artifact is missing: {}", artifact(&config).display())
    );

    // The plan's check looks at the program before the artifacts, so with both gone it is the
    // program that is reported: one check, in its order.
    std::fs::remove_file(program(&config)).unwrap();
    assert_eq!(
        refusal(&config),
        format!(
            "backend executable is missing or not executable: {}",
            program(&config).display()
        )
    );
}

/// Points every llama.cpp backend of the catalog at `program`.
fn set_program(config: &mut Config, program: &str) {
    for backend in config.backends.values_mut() {
        if backend.kind == BackendKind::LlamaCpp {
            backend.program = PathBuf::from(program);
        }
    }
}

/// A bare program name is looked up on `PATH`, as the primary's start does; the probe used to
/// stat the name against the working directory and refuse it. `sh` is only looked up, never run.
#[test]
fn probe_start_looks_a_bare_program_up_on_path() {
    let temp = TempDir::new("probe-plan");
    let mut config = catalog(&temp);

    set_program(&mut config, "sh");
    preflight_probe_start(
        &config,
        &start_request(),
        None,
        &EngineBuilds::static_only(),
    )
    .expect("sh is on PATH on a unix host");

    set_program(&mut config, "no-such-engine-server");
    assert_eq!(
        refusal(&config),
        "backend executable is missing or not executable: no-such-engine-server"
    );
}

/// A split model is usable only when every shard is installed, and the shard that is missing is
/// named the way the missing model file is.
#[test]
fn probe_start_names_a_missing_split_shard_as_the_missing_artifact() {
    let temp = TempDir::new("probe-plan");
    let mut config = catalog(&temp);
    let first = "split-00001-of-00002.gguf";
    std::fs::write(config.settings.model_dir.join(first), b"").unwrap();
    config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .unwrap()
        .file = first.to_string();

    assert_eq!(
        refusal(&config),
        format!(
            "model artifact is missing: {}",
            config
                .settings
                .model_dir
                .join("split-00002-of-00002.gguf")
                .display()
        )
    );
}

/// The artifacts a launch names beyond the model are the plan's check too, and keep the launch
/// error's own text.
#[test]
fn probe_start_reports_a_missing_projector_with_the_launch_text() {
    let temp = TempDir::new("probe-plan");
    let mut config = catalog(&temp);
    let missing = config.settings.model_dir.join("missing-mmproj.gguf");
    config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .unwrap()
        .mmproj = Some("missing-mmproj.gguf".to_string());

    assert!(
        refusal(&config).contains(&format!("missing mmproj: {}", missing.display())),
        "{}",
        refusal(&config)
    );
}

#[test]
fn probe_plan_carries_the_context_as_a_request_argument() {
    let temp = TempDir::new("probe-plan");
    let mut config = catalog(&temp);
    config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .unwrap()
        .args
        .extend(["--parallel".to_string(), "2".to_string()]);
    let port = Port::from(18_080);

    let plan =
        probe_case_plan(&config, &EngineBuilds::static_only(), &job(), 65_536, port).unwrap();

    assert_eq!(plan.role(), LaunchRole::Probe { context: 65_536 });
    assert_eq!(plan.stage(), PlanStage::Built);
    let args = &plan.built().args;
    assert_eq!(
        args.iter().filter(|arg| *arg == "-c").count(),
        1,
        "{args:?}"
    );
    assert!(
        args.windows(2).any(|pair| pair == ["-c", "65536"]),
        "{args:?}"
    );
    assert_eq!(
        args.iter().filter(|arg| *arg == "--parallel").count(),
        1,
        "the row's slot count stays: {args:?}"
    );
    assert!(
        args.windows(2).any(|pair| pair == ["--parallel", "2"]),
        "{args:?}"
    );
    assert_eq!(plan.command().port, port);
    // Nothing but the plan's resolve stands between the request and the command.
    let request = LaunchRequest {
        model: MODEL.to_string(),
        preset: "balanced".to_string(),
        port: Some(port),
        extra_args: vec!["-c".to_string(), "65536".to_string()],
    };
    assert_eq!(plan.command(), &build_command(&config, &request).unwrap());
}
