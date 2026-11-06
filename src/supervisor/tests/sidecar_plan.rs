//! The approval sidecar starts from a `Sidecar` launch plan: resolved from the catalog and the
//! request alone, checked before the sidecar it replaces is stopped, and spawned as the plan
//! rendered it. Nothing decorates it, so the plan needs none of the inputs a primary launch
//! prepares (a conversation directory, a staged cache path).

use super::*;
use crate::launch::plan::{LaunchRole, PlanStage};
use crate::launcher::build_command;

const SIDECAR: &str = "dense-test";

/// The launch lines the fake backend logged, oldest first, without the leading `fake `.
fn launches(log: &Path) -> Vec<String> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("fake "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn sidecar_plan_is_resolved_and_checked_without_decoration_inputs() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &ready_script(&log));
    config.settings.approval_model = Some(SIDECAR.to_string());
    // With the prompt cache on, the adapter adds the slot-save path; nothing else may be added.
    config.settings.prompt_cache = true;
    let program = config.backends["llama-cpp"].program.clone();
    let request = LaunchRequest {
        model: SIDECAR.to_string(),
        preset: config.settings.approval_preset.clone(),
        port: Some(config.settings.approval_port),
        extra_args: Vec::new(),
    };
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);

    let plan = supervisor.approval_plan(&request).unwrap();

    assert_eq!(plan.role(), LaunchRole::Sidecar);
    assert_eq!(plan.stage(), PlanStage::Built);
    assert!(
        plan.built()
            .args
            .iter()
            .any(|arg| arg == "--slot-save-path"),
        "the cache is on: {:?}",
        plan.built().args
    );
    assert_eq!(plan.command(), plan.built(), "nothing decorates a sidecar");
    assert_eq!(
        plan.command(),
        &build_command(&supervisor.config, &request).unwrap(),
        "the plan renders what the supervisor built before it had plans"
    );

    supervisor
        .start_approval_sidecar(EventKind::ApprovalStarted)
        .unwrap();
    wait_for_file_contains(&log, "fake");
    assert_eq!(launches(&log), [plan.command().args.join(" ")]);

    // The check runs before the running sidecar is touched: a program that went missing is
    // refused, and the sidecar that serves keeps serving.
    fs::remove_file(&program).unwrap();
    let error = supervisor
        .start_approval_sidecar(EventKind::ApprovalRestarted)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("backend executable missing or not executable"),
        "{error}"
    );
    assert!(supervisor.approval.is_running());
    assert_eq!(
        launches(&log).len(),
        1,
        "the refused restart started nothing"
    );
    supervisor.stop_approval_child().unwrap();
}
