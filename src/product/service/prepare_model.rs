//! `ProductAction::PrepareModel`: the tool steps that make a downloaded model ready for its engine
//! (`pairs::prepared::runs` expands them from the candidate). Each step is a script below the
//! installed runtime's directory, run with that runtime's Python as an owned child with a deadline,
//! cancellation and the job's log (`archive::run_tool`). Nothing goes through a shell: every
//! argument is one argv element.
//!
//! The tool is a file of the runtime and the made file lies in the work folder, which lies in the
//! models folder. All of it is checked before the first step starts, because the steps come from a
//! candidates file the person can write.

use super::ProductService;
use super::actions::ActionResult;
use super::archiving::{inside, really_inside};
use crate::control_error::Cause;
use crate::product::ProductError;
use crate::product::archive::{self, ArchiveError};
use crate::product::jobs::JobHandle;
use crate::product::types::{PrepareRequest, PrepareRun};
use serde_json::json;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// How long one step may run: packing a model takes a long time.
const STEP_DEADLINE: Duration = Duration::from_secs(3600);

/// Why a model was not prepared. Steps are counted from 1.
#[derive(Debug, thiserror::Error)]
pub(super) enum PrepareError {
    #[error("no runtime `{id}` is installed")]
    NoRuntime { id: String },
    #[error("runtime `{id}` has no directory of its own to take tools from")]
    NoRuntimeDirectory { id: String },
    #[error("step {step}: the tool `{tool}` is not a file below the runtime's tools")]
    ToolOutside { step: usize, tool: String },
    #[error("step {step}: {} is not inside the work folder {}", .path.display(), .work.display())]
    MakesOutside {
        step: usize,
        path: PathBuf,
        work: PathBuf,
    },
    #[error("the work folder {} is not inside the models folder", .path.display())]
    WorkOutside { path: PathBuf },
    #[error("create the work folder {}: {source}", .path.display())]
    CreateWork {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("step {step} (`{tool}`) failed: {source}")]
    Step {
        step: usize,
        tool: String,
        #[source]
        source: ArchiveError,
    },
}

/// A step that passed the checks: the tool's path and the run.
struct Checked<'a> {
    tool: PathBuf,
    run: &'a PrepareRun,
}

impl ProductService {
    /// Runs the steps of `request` with the Python of the installed runtime it names.
    pub(super) fn prepare_model(&self, request: &PrepareRequest, job: &JobHandle) -> ActionResult {
        let PrepareRequest {
            runtime,
            work,
            runs,
        } = request;
        let state = self.persisted_state()?;
        let registration = state
            .runtimes
            .iter()
            .find(|candidate| &candidate.id == runtime)
            .ok_or_else(|| PrepareError::NoRuntime {
                id: runtime.clone(),
            })
            .map_err(failed)?;
        let directory = registration.runtime_dir.as_deref().ok_or_else(|| {
            failed(PrepareError::NoRuntimeDirectory {
                id: runtime.clone(),
            })
        })?;
        check_work(&self.inner.paths.models, work).map_err(failed)?;
        let (ran, skipped) =
            prepare(&registration.program, directory, work, runs, job).map_err(failed)?;
        Ok((
            json!({"ran": ran, "skipped": skipped}),
            format!("Prepared the model: {ran} steps run, {skipped} already done"),
        ))
    }
}

/// The work folder lies in the models folder, where the model it prepares is.
fn check_work(models: &Path, work: &Path) -> Result<(), PrepareError> {
    if inside(models, work) {
        return Ok(());
    }
    Err(PrepareError::WorkOutside {
        path: work.to_path_buf(),
    })
}

/// The error of the job: a cancelled step is a cancellation, every other failure is kept whole.
fn failed(error: PrepareError) -> ProductError {
    match error {
        PrepareError::Step {
            source: ArchiveError::Cancelled(cancelled),
            ..
        } => ProductError::Cancelled(cancelled),
        other => ProductError::Prepare(Cause::new(other)),
    }
}

/// Runs the steps of `runs` in order with `program`, skipping a step whose made file exists, and
/// returns how many ran and how many were skipped. Nothing starts before every step is checked.
pub(super) fn prepare(
    program: &Path,
    runtime_dir: &Path,
    work: &Path,
    runs: &[PrepareRun],
    job: &JobHandle,
) -> Result<(usize, usize), PrepareError> {
    let checked = runs
        .iter()
        .enumerate()
        .map(|(index, run)| check(index + 1, runtime_dir, work, run))
        .collect::<Result<Vec<_>, _>>()?;
    std::fs::create_dir_all(work).map_err(|source| PrepareError::CreateWork {
        path: work.to_path_buf(),
        source,
    })?;
    let mut skipped = 0;
    for (index, step) in checked.iter().enumerate() {
        if step.run.makes.exists() {
            skipped += 1;
            continue;
        }
        let mut args = vec![step.tool.to_string_lossy().into_owned()];
        args.extend(step.run.args.iter().cloned());
        archive::run_tool(program, &args, STEP_DEADLINE, job).map_err(|source| {
            PrepareError::Step {
                step: index + 1,
                tool: step.run.tool.clone(),
                source,
            }
        })?;
    }
    Ok((checked.len() - skipped, skipped))
}

/// The tool of `run` as a path below `runtime_dir`, built from its plain parts and confirmed inside
/// the directory, and the made file confirmed inside `work`.
fn check<'a>(
    step: usize,
    runtime_dir: &Path,
    work: &Path,
    run: &'a PrepareRun,
) -> Result<Checked<'a>, PrepareError> {
    let outside = || PrepareError::ToolOutside {
        step,
        tool: run.tool.clone(),
    };
    let relative = Path::new(&run.tool);
    if !relative.starts_with("tools")
        || relative.components().count() < 2
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(outside());
    }
    let tool = runtime_dir.join(relative);
    if !(inside(runtime_dir, &tool) && really_inside(runtime_dir, &tool)) {
        return Err(outside());
    }
    if !inside(work, &run.makes) {
        return Err(PrepareError::MakesOutside {
            step,
            path: run.makes.clone(),
            work: work.to_path_buf(),
        });
    }
    Ok(Checked { tool, run })
}

#[cfg(test)]
mod tests;
