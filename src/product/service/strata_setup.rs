//! Prepares any model the installed Strata knows, with that Strata's own setup.
//!
//! The app has launches of its own for the families it was tuned with. Every other file goes to the
//! installed release: its scan and its family tables recognise the model, its setup fetches the
//! engine program from Strata's signed feed, takes the companions of the model and writes how it
//! starts (`strata_setup.py`, run by the runtime's Python). A Strata that learned a new model
//! brings it with the update; no model is named here. What Strata cannot run is refused in
//! Strata's own words.

use super::prepare_model::{self, tool_words_of};
use super::{CatalogBinding, ProductService};
use crate::backend_kind::BackendKind;
use crate::backends::strata_setup::{RESULT, components};
use crate::control_error::Cause;
use crate::launch::argv::{filter_options, last_option_value};
use crate::launcher::fit::screen_reserve::launch_mib;
use crate::product::ProductError;
use crate::product::archive::{ArchiveError, Tool, ToolLog};
use crate::product::engine_recommendation::Machine;
use crate::product::jobs::JobHandle;
use crate::product::recipes::tested_version;
use crate::product::types::{
    JobStage, ModelDraft, ProductPlatform, RuntimeOwnership, RuntimeRegistration,
};
use crate::sync::LockExt;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DRIVER: &str = include_str!("strata_setup.py");
const SHAPE_DRIVER: &str = include_str!("strata_shape.py");
/// The folder of the setup's own files below the work folder of a model.
const HOME: &str = "strata";
/// The result the driver writes, and the launch reads.
const RESULT_FILE: &str = "start.json";
/// The setup may fetch an engine program and the companions of a model.
const DEADLINE: Duration = Duration::from_secs(4 * 3600);

#[derive(Debug, thiserror::Error)]
enum SetupError {
    #[error("Strata's own setup could not prepare this model: {0}")]
    Refused(String),
    #[error("Strata's own setup left no readable result at {}: {reason}", .path.display())]
    Result { path: PathBuf, reason: String },
}

fn refused(error: SetupError) -> ProductError {
    ProductError::Prepare(Cause::new(error))
}

/// Whether the runtime folder `root` is a release whose setup can take a file of any family.
pub(crate) fn can_set_up(root: &Path) -> bool {
    root.join("setup.py").is_file() && root.join("strata_control/model_scan.py").is_file()
}

impl ProductService {
    /// `draft` as a row of a model Strata's own setup prepared, or `None` when the runtime of the
    /// draft is a Strata without such a setup.
    pub(super) fn setup_draft(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
    ) -> Result<Option<ModelDraft>, ProductError> {
        let Some(runtime) = self.registration_of(&draft.runtime_id)? else {
            return Ok(None);
        };
        let Some(root) = runtime.runtime_dir.as_deref().filter(|dir| can_set_up(dir)) else {
            return Ok(None);
        };
        let home = self.prepared_dir(draft).join(HOME);
        let subject = Subject {
            model: &draft.artifact,
            home: &home,
            label: &draft.display_name,
            context: draft.context,
        };
        let vision = self.run_strata_setup(&runtime, root, &subject, job)?;
        Ok(Some(row(draft, &home.join(RESULT_FILE), vision)))
    }

    /// Whether the runtime `rt` is a managed release other than the one this build was tested with:
    /// its engine programs then come from Strata's own updater, not from the pins of this build.
    pub(super) fn brings_engines(&self, rt: &RuntimeRegistration) -> bool {
        let tested = tested_version(BackendKind::Strata, &ProductPlatform::current());
        rt.ownership == RuntimeOwnership::Managed
            && tested != Some(rt.version.as_str())
            && rt.runtime_dir.as_deref().is_some_and(can_set_up)
    }

    /// Installs the engine program `shape` into the runtime with Strata's own updater.
    pub(super) fn update_shape(
        &self,
        runtime: &RuntimeRegistration,
        root: &Path,
        shape: &str,
        job: &JobHandle,
    ) -> Result<(), ProductError> {
        job.running(JobStage::Preparing, "Fetching the model's Strata engine");
        let args = [
            "-B",
            "-s",
            "-c",
            SHAPE_DRIVER,
            &root.to_string_lossy(),
            shape,
        ];
        let args = args.map(str::to_owned);
        run_python(runtime, &args, (root, root), job)
    }

    /// Runs the setup and answers whether it turned the pictures of the model on.
    fn run_strata_setup(
        &self,
        runtime: &RuntimeRegistration,
        root: &Path,
        subject: &Subject<'_>,
        job: &JobHandle,
    ) -> Result<bool, ProductError> {
        job.running(JobStage::Preparing, "Preparing with Strata's own setup");
        let paths = &self.inner.paths;
        let card = Machine::of(&self.inner.snapshot.lock_recover().hardware)
            .largest_card_mib()
            .filter(|mib| *mib > 0);
        let result = subject.home.join(RESULT_FILE);
        let args = driver_args(
            root,
            subject,
            &paths.root.join("strata/models"),
            &result,
            card.map(launch_mib),
        );
        run_python(runtime, &args, (root, subject.home), job)?;
        read_vision(&result)
    }

    /// Prepares the models of the Strata runtime `id` again that its own setup prepared, after that
    /// runtime was replaced: the engine programs lie in the runtime. Answers a warning for each that
    /// could not be.
    pub(super) fn restore_setups(
        &self,
        pin: &CatalogBinding,
        id: &str,
        job: &JobHandle,
    ) -> Result<Vec<String>, ProductError> {
        let models = self.strata_models(pin, id)?;
        let Some(runtime) = self.registration_of(id)? else {
            return Ok(Vec::new());
        };
        let Some(root) = runtime.runtime_dir.as_deref() else {
            return Ok(Vec::new());
        };
        let mut warnings = Vec::new();
        for model in models {
            let Some(result) = last_option_value(&model.args, &[RESULT]).map(PathBuf::from) else {
                continue;
            };
            let Some(home) = result.parent() else {
                continue;
            };
            let artifact = self.inner.paths.models.join(&model.file);
            let subject = Subject {
                model: &artifact,
                home,
                label: &model.key,
                context: model.context,
            };
            if let Err(error) = self.run_strata_setup(&runtime, root, &subject, job) {
                warnings.push(format!("{}: {error}", model.key));
            }
        }
        Ok(warnings)
    }
}

/// Runs the Python of the runtime folder `root` as Strata's installer mode, whose own files go to
/// `home` and whose engine programs go to the runtime.
fn run_python(
    runtime: &RuntimeRegistration,
    args: &[String],
    (root, home): (&Path, &Path),
    job: &JobHandle,
) -> Result<(), ProductError> {
    let components = components(root);
    let mut env = prepare_model::environment(None);
    env.extend([
        ("STRATA_CONTROL_INSTALL", Some(OsStr::new("1"))),
        ("STRATA_INSTALL_DIR", Some(home.as_os_str())),
        ("STRATA_COMPONENTS_DIR", Some(components.as_os_str())),
        ("PYTHONUTF8", Some(OsStr::new("1"))),
    ]);
    let tool = Tool {
        path: &runtime.program,
        args,
        timeout: DEADLINE,
        env: &env,
    };
    let ran = ToolLog::open(job)?.run_tool(&tool, job);
    ran.map_err(|error| setup_failed(error, job))
}

/// The model one run of the setup is for.
struct Subject<'a> {
    model: &'a Path,
    home: &'a Path,
    label: &'a str,
    context: u32,
}

fn driver_args(
    root: &Path,
    subject: &Subject<'_>,
    shared: &Path,
    result: &Path,
    reserve_mib: Option<u64>,
) -> Vec<String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut args = ["-B", "-s", "-c", DRIVER].map(str::to_owned).to_vec();
    for (name, value) in [
        ("--runtime-dir", text(root)),
        ("--model", text(subject.model)),
        ("--home", text(subject.home)),
        ("--shared", text(shared)),
        ("--label", subject.label.to_owned()),
        ("--result", text(result)),
        ("--context", subject.context.to_string()),
    ] {
        args.extend([name.to_owned(), value]);
    }
    if let Some(reserve) = reserve_mib {
        args.extend(["--vram-reserve-mib".to_owned(), reserve.to_string()]);
    }
    args
}

/// The setup's own last words where it ran and refused; a cancel stays a cancel.
fn setup_failed(error: ArchiveError, job: &JobHandle) -> ProductError {
    if matches!(error, ArchiveError::Cancelled(_)) {
        return error.into();
    }
    match tool_words_of(job) {
        Some(words) => refused(SetupError::Refused(words)),
        None => error.into(),
    }
}

fn read_vision(result: &Path) -> Result<bool, ProductError> {
    let unread = |reason: String| {
        refused(SetupError::Result {
            path: result.to_path_buf(),
            reason,
        })
    };
    let text = std::fs::read_to_string(result).map_err(|error| unread(error.to_string()))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| unread(error.to_string()))?;
    Ok(value.get("vision").and_then(Value::as_bool) == Some(true))
}

fn row(draft: &ModelDraft, result: &Path, vision: bool) -> ModelDraft {
    let mut row = draft.clone();
    let given: Vec<String> = (row.fields.get("args").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .filter_map(|arg| arg.as_str().map(str::to_owned))
        .collect();
    let mut args = filter_options(&given, &[RESULT]);
    args.retain(|arg| arg != "--vision");
    args.extend([RESULT.to_owned(), result.display().to_string()]);
    if vision {
        args.push("--vision".to_owned());
    }
    if row.fields.is_null() {
        row.fields = json!({});
    }
    row.fields["args"] = json!(args);
    row
}
