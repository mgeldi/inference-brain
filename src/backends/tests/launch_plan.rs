//! The launch plan at `Built` against the 22 pinned commands: it renders what the adapter renders,
//! derives the facts the identity goldens pin and the slots `/models` publishes, and resolves
//! without touching the disk.

use super::adapter_resolution::through_the_registry;
use super::{Build, Case, EXPECTED, all_cases_with, assert_pinned};
use super::{catalog, model_mut, polystrata_config, request, strata_config, strings};
use crate::backend_kind::engine::EngineBuild;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::params::launch_params_json;
#[cfg(all(unix, target_arch = "x86_64"))]
use crate::launch::plan::PlanFacts;
use crate::launch::plan::{LaunchPlan, LaunchRole, PlanStage};
use crate::launch::slots::ModelSlots;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::launcher::build_command;
use crate::testkit::TempDir;
#[cfg(all(unix, target_arch = "x86_64"))]
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// What one resolved plan said, in resolution order. Only the identity goldens, which are pinned
/// on the host that took them, compare with it.
#[cfg(all(unix, target_arch = "x86_64"))]
struct Captured {
    built: LaunchCommand,
    facts: PlanFacts,
}

#[cfg(all(unix, target_arch = "x86_64"))]
thread_local! {
    static PLANS: RefCell<Vec<Captured>> = const { RefCell::new(Vec::new()) };
}

fn resolve(config: &Config, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
}

/// The route of a case through the plan: checks the plan's own invariants against the adapter
/// called directly, records its facts and returns `built`, which the shared table then pins like
/// any other route.
fn through_the_plan(
    config: &Config,
    request: &LaunchRequest,
) -> Result<LaunchCommand, LaunchError> {
    let plan = resolve(config, request)?;
    assert_eq!(plan.role(), LaunchRole::Preview);
    assert_eq!(plan.stage(), PlanStage::Built);
    assert_eq!(plan.command(), plan.built());
    // `build_command` is the plan's built command, so neither can be measured against the other.
    // The oracle is the adapter, called with no plan and no launcher in between.
    let oracle = through_the_registry(config, request)?;
    assert_eq!(*plan.built(), oracle);
    assert_eq!(build_command(config, request)?, oracle);
    assert!(std::ptr::eq(plan.spec(), plan.built().backend.spec()));
    assert_eq!(*plan.build(), EngineBuild::static_for(plan.spec()));
    assert_eq!(plan.params_json(), launch_params_json(&plan.built().args));
    #[cfg(all(unix, target_arch = "x86_64"))]
    PLANS.with(|plans| {
        plans.borrow_mut().push(Captured {
            built: plan.built().clone(),
            facts: plan.facts().clone(),
        });
    });
    Ok(plan.built().clone())
}

/// Every pinned case through the plan, for the table to pin.
fn pinned_cases_through_the_plan(root: &TempDir) -> Vec<Case> {
    #[cfg(all(unix, target_arch = "x86_64"))]
    PLANS.with(|plans| plans.borrow_mut().clear());
    let route: Build = through_the_plan;
    all_cases_with(root, route)
}

#[test]
fn plan_built_equals_build_command_for_the_22_pinned_commands() {
    let root = TempDir::new("launch-plan-pinned");
    let cases = pinned_cases_through_the_plan(&root);
    assert_eq!(cases.len(), EXPECTED.len());
    assert_pinned(&root, cases);
}

#[cfg(all(unix, target_arch = "x86_64"))]
#[test]
fn facts_slots_equal_the_identity_golden_slots() {
    use super::identity_goldens::{IDENTITY_GOLDENS, PINNED_CONTEXT};
    let root = TempDir::new("launch-plan-golden-slots");
    let cases = pinned_cases_through_the_plan(&root);
    let plans = PLANS.with(|plans| std::mem::take(&mut *plans.borrow_mut()));
    assert_eq!(cases.len(), IDENTITY_GOLDENS.len());
    assert_eq!(plans.len(), IDENTITY_GOLDENS.len());
    for (captured, (name, golden)) in plans.iter().zip(IDENTITY_GOLDENS) {
        // The golden divides the pinned context; the plan, the row's. The slot count and the
        // offload fact do not depend on it, and the pinned context over the plan's own
        // arguments gives the golden's per-slot window.
        assert_eq!(
            captured.facts.slots.parallel_slots, golden.parallel_slots,
            "{name}: slot count"
        );
        assert_eq!(
            captured.facts.offloads_weights, golden.offloads_weights,
            "{name}: offloads weights"
        );
        let at_pinned_context = crate::model_slots::derive(
            captured.built.backend,
            PINNED_CONTEXT,
            &captured.built.args,
        );
        assert_eq!(
            at_pinned_context.slot_context, golden.slot_context,
            "{name}: slot window"
        );
    }
}

/// A catalog row that states slot flags, the preset that is the default preset, and the slots the
/// row has with that preset.
struct SlotRow {
    name: &'static str,
    model: &'static str,
    context: u32,
    row_args: &'static [&'static str],
    default_preset: &'static [&'static str],
    slots: ModelSlots,
}

const SLOT_ROWS: [SlotRow; 5] = [
    SlotRow {
        name: "llama.cpp, slots stated by the row",
        model: "llama-test",
        context: 153_600,
        row_args: &["--parallel", "4"],
        default_preset: &[],
        slots: ModelSlots {
            parallel_slots: Some(4),
            slot_context: Some(38_400),
        },
    },
    SlotRow {
        name: "llama.cpp, slots and a pooled KV stated by the default preset",
        model: "llama-test",
        context: 153_600,
        row_args: &[],
        default_preset: &["-np", "2", "-kvu"],
        slots: ModelSlots {
            parallel_slots: Some(2),
            slot_context: None,
        },
    },
    SlotRow {
        name: "llama.cpp, the preset's context does not move the row's window",
        model: "llama-test",
        context: 153_600,
        row_args: &["--parallel", "4"],
        default_preset: &["-c", "65536"],
        slots: ModelSlots {
            parallel_slots: Some(4),
            slot_context: Some(38_400),
        },
    },
    SlotRow {
        name: "NInfer, a pool shared by two lanes and a request limit from the preset",
        model: "ninfer-test",
        context: 16_384,
        row_args: &["--max-concurrency", "2", "--kv-capacity", "16384"],
        default_preset: &["--max-context", "4096"],
        slots: ModelSlots {
            parallel_slots: Some(2),
            slot_context: Some(4_096),
        },
    },
    SlotRow {
        name: "vLLM, which states no slot flag",
        model: "vllm-test",
        context: 4_096,
        row_args: &["--parallel", "4"],
        default_preset: &[],
        slots: ModelSlots {
            parallel_slots: None,
            slot_context: None,
        },
    },
];

#[test]
fn facts_slots_equal_the_slots_models_publishes_for_rows_that_state_slot_flags() {
    let root = TempDir::new("launch-plan-slot-rows");
    for row in &SLOT_ROWS {
        let mut config = catalog(&root);
        config
            .presets
            .insert("slots".into(), strings(row.default_preset));
        config.settings.default_preset = "slots".into();
        let model = model_mut(&mut config, row.model);
        model.args = strings(row.row_args);
        model.context = row.context;

        // `/models` publishes this for the row; the plan's facts must be the same value.
        let model = config.resolve_model(row.model).unwrap();
        let published = crate::model_slots::for_model(&config, model);
        let plan = resolve(&config, &request(row.model, "slots", None, &[])).unwrap();
        assert_eq!(plan.facts().slots, published, "{}", row.name);
        // Both are also what the row's flags say, so an oracle that drifted with the code would
        // be caught.
        assert_eq!(published, row.slots, "{}", row.name);
    }
}

/// Every path below `root`, sorted.
fn tree(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    paths
}

#[test]
fn resolve_creates_no_directory_and_reads_no_file() {
    let root = TempDir::new("launch-plan-pure");
    let mut polystrata = polystrata_config(&root);
    model_mut(&mut polystrata, "polystrata-test").context = 4096;
    let subjects = [
        (catalog(&root), "llama-test"),
        (catalog(&root), "vllm-test"),
        (catalog(&root), "ninfer-test"),
        (catalog(&root), "freetoken-test"),
        (strata_config(&root), "llama-test"),
        (polystrata, "polystrata-test"),
    ];
    let before = tree(root.path());
    for (config, key) in &subjects {
        // The weights of the fixture rows are not on this disk: a plan that read them would fail.
        resolve(config, &request(key, "balanced", None, &[])).unwrap();
    }
    assert_eq!(tree(root.path()), before);
    assert!(!root.join("prompt-cache").exists());
    assert!(!root.join("cache-staging").exists());
}

#[cfg(unix)]
#[test]
fn check_returns_the_same_error_text_as_validate_launch() {
    use crate::launcher::validate_launch;
    let root = TempDir::new("launch-plan-check");
    let asked = request("llama-test", "balanced", None, &[]);
    // Both routes give the same verdict and, on a failure, the same text; the text is returned.
    // The command validated is the adapter's own, not the plan's.
    let same_verdict = |config: &Config| -> Result<(), String> {
        let plan = resolve(config, &asked).unwrap();
        let command = through_the_registry(config, &asked).unwrap();
        let checked = plan.check(config).map_err(|error| error.to_string());
        let validated = validate_launch(config, &command).map_err(|error| error.to_string());
        assert_eq!(checked, validated);
        checked
    };

    let mut config = catalog(&root);
    let missing_weights = same_verdict(&config).unwrap_err();
    assert!(missing_weights.contains("test.gguf"), "{missing_weights}");

    root.write("models/test.gguf", b"weights");
    same_verdict(&config).unwrap();

    config.backends.get_mut("llama-cpp").unwrap().program = root.join("no-such-server");
    let missing_program = same_verdict(&config).unwrap_err();
    assert!(
        missing_program.contains("no-such-server"),
        "{missing_program}"
    );
}
