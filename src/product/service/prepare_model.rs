//! `ProductAction::PrepareModel`: the tool steps that make a downloaded model ready for its engine.
//! The action names a candidate and an installed runtime; the steps come from the candidate the
//! service loads itself (`pairs::runs`), never from the caller. Each step is a script below the
//! runtime's directory, run with that runtime's Python as an owned child with a deadline,
//! cancellation and the job's log (`archive::ToolLog`, one log for all steps). Nothing goes through
//! a shell: every argument is one argv element.
//!
//! A step is done when the file it makes exists **and** its marker `<makes>.done` does: the marker
//! is written, atomically, only after the tool succeeded and made the file, so a run that was
//! aborted or timed out leaves a file that is removed and made again, not one that counts.
//!
//! A step gets the app's environment less the variables in [`REMOVED`], with which Strata's tools
//! would read another gguf-py, another revision or source of the MTP layers, or skip the check of
//! their digests: what a tool reads of these is what the product sets.

use super::ProductService;
use super::actions::ActionResult;
use super::hf::model_target;
use crate::control_error::Cause;
use crate::platform::fs::{Mode, write_atomic};
use crate::product::ProductError;
use crate::product::archive::{ArchiveError, Env, Tool, ToolLog};
use crate::product::jobs::JobHandle;
use crate::product::pairs::{ExpandError, Run, places, runs};
use serde_json::json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one prepare step may run: packing a model takes a long time.
const STEP_DEADLINE: Duration = Duration::from_secs(3600);

/// The interpreter's flags: ignore `PYTHON*` variables and the user's site packages.
const ISOLATED: [&str; 2] = ["-E", "-s"];

/// The variables a step is never given from the app's environment: the gguf-py Strata's tools
/// import, and the revision, source, pin check and hub endpoints `mtp_fetch.py` reads.
const REMOVED: [&str; 6] = [
    "STRATA_GGUF_PY",
    "STRATA_MTP_REVISION",
    "STRATA_SOURCE",
    "STRATA_ALLOW_UNPINNED",
    "HF_ENDPOINT",
    "MODELSCOPE_ENDPOINT",
];

/// Why a model was not prepared. Steps are counted from 1.
#[derive(Debug, thiserror::Error)]
pub(super) enum PrepareError {
    #[error("no candidate `{id}` is listed")]
    UnknownPair { id: String },
    #[error("candidate `{id}` has no prepare steps")]
    NotPrepared { id: String },
    #[error("no runtime `{id}` is installed")]
    NoRuntime { id: String },
    #[error("runtime `{id}` has no directory of its own to take tools from")]
    NoRuntimeDirectory { id: String },
    #[error("runtime `{runtime}` is a {found} runtime, and candidate `{id}` needs {wanted}")]
    WrongEngine {
        runtime: String,
        id: String,
        found: String,
        wanted: String,
    },
    #[error("the model is not where it can be read: {0}")]
    Model(String),
    #[error(transparent)]
    Places(#[from] ExpandError),
    #[error("step {step}: the tool `{tool}` is not a file of the runtime")]
    ToolOutside { step: usize, tool: String },
    #[error("step {step}: {} could not be set up: {source}", .path.display())]
    Files {
        step: usize,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("step {step} (`{tool}`) ended without making {}", .path.display())]
    MakesMissing {
        step: usize,
        tool: String,
        path: PathBuf,
    },
    #[error("step {step} (`{tool}`) failed: {source}")]
    Step {
        step: usize,
        tool: String,
        #[source]
        source: ArchiveError,
    },
    #[error(transparent)]
    Log(#[from] ArchiveError),
}

/// What a request resolves to: the interpreter and the runtime it belongs to, and the steps.
struct Plan {
    program: PathBuf,
    runtime_dir: PathBuf,
    work: PathBuf,
    runs: Vec<Run>,
}

impl ProductService {
    /// Runs the prepare steps of candidate `pair` with the Python of the installed runtime `runtime`.
    pub(super) fn prepare(&self, pair: &str, runtime: &str, job: &JobHandle) -> ActionResult {
        let plan = self.plan(pair, runtime).map_err(failed)?;
        let env = environment();
        let python = Interpreter {
            program: &plan.program,
            flags: &ISOLATED,
            env: &env,
        };
        let (ran, skipped) =
            prepare(&python, &plan.runtime_dir, &plan.work, &plan.runs, job).map_err(failed)?;
        Ok((
            json!({"ran": ran, "skipped": skipped}),
            format!("Prepared the model: {ran} steps run, {skipped} already done"),
        ))
    }

    /// The candidate, the runtime and the places of the model; the engine of the runtime must be the
    /// candidate's.
    fn plan(&self, pair: &str, runtime: &str) -> Result<Plan, PrepareError> {
        let paths = &self.inner.paths;
        let offers = self.inner.rankings.offers(&paths.root);
        let offer = offers
            .iter()
            .find(|offer| offer.id == pair)
            .ok_or_else(|| PrepareError::UnknownPair { id: pair.into() })?;
        if !offer.prepares() {
            return Err(PrepareError::NotPrepared { id: pair.into() });
        }
        let state = self
            .persisted_state()
            .map_err(|error| PrepareError::Model(error.to_string()))?;
        let registration = state
            .runtimes
            .iter()
            .find(|candidate| candidate.id == runtime)
            .ok_or_else(|| PrepareError::NoRuntime { id: runtime.into() })?;
        if registration.backend != offer.backend.as_str() {
            return Err(PrepareError::WrongEngine {
                runtime: runtime.into(),
                id: pair.into(),
                found: registration.backend.clone(),
                wanted: offer.backend.as_str().into(),
            });
        }
        let runtime_dir = registration
            .runtime_dir
            .clone()
            .ok_or_else(|| PrepareError::NoRuntimeDirectory { id: runtime.into() })?;
        let model = model_target(paths, &offer.repo, &offer.file)
            .map_err(|error| PrepareError::Model(error.to_string()))?;
        let places = places(offer, &model);
        Ok(Plan {
            program: registration.program.clone(),
            runtime_dir,
            work: places.work().to_path_buf(),
            runs: runs(offer, &places)?,
        })
    }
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

/// What a step is given of the environment: every variable of [`REMOVED`] taken away.
fn environment() -> Vec<(&'static str, Option<&'static OsStr>)> {
    REMOVED.iter().map(|name| (*name, None)).collect()
}

/// How the interpreter is started: the program, the flags before the script and the environment.
pub(super) struct Interpreter<'a> {
    pub(super) program: &'a Path,
    pub(super) flags: &'a [&'a str],
    pub(super) env: Env<'a>,
}

/// Runs the steps of `runs` in order with `python` and returns how many ran and how many were
/// already done. A step stops the preparation when its tool fails or does not make its file.
pub(super) fn prepare(
    python: &Interpreter<'_>,
    runtime_dir: &Path,
    work: &Path,
    runs: &[Run],
    job: &JobHandle,
) -> Result<(usize, usize), PrepareError> {
    let files = |step, path: &Path| {
        let path = path.to_path_buf();
        move |source| PrepareError::Files { step, path, source }
    };
    std::fs::create_dir_all(work).map_err(files(0, work))?;
    let log = ToolLog::open(job)?;
    let mut skipped = 0;
    for (index, run) in runs.iter().enumerate() {
        let step = index + 1;
        let marker = marker_of(&run.makes);
        if run.makes.exists() && marker.exists() {
            skipped += 1;
            continue;
        }
        remove_stale(&run.makes).map_err(files(step, &run.makes))?;
        let tool = tool_path(step, runtime_dir, &run.tool)?;
        let mut args = python
            .flags
            .iter()
            .map(|flag| (*flag).to_owned())
            .collect::<Vec<_>>();
        args.push(tool.to_string_lossy().into_owned());
        args.extend(run.args.iter().cloned());
        let tool = Tool {
            path: python.program,
            args: &args,
            timeout: STEP_DEADLINE,
            env: python.env,
        };
        log.run_tool(&tool, job)
            .map_err(|source| PrepareError::Step {
                step,
                tool: run.tool.clone(),
                source,
            })?;
        if !run.makes.exists() {
            return Err(PrepareError::MakesMissing {
                step,
                tool: run.tool.clone(),
                path: run.makes.clone(),
            });
        }
        write_atomic(&marker, b"done\n", Mode::Private).map_err(files(step, &marker))?;
    }
    Ok((runs.len() - skipped, skipped))
}

/// The file that says the tool finished: `<makes>.done`.
fn marker_of(makes: &Path) -> PathBuf {
    let mut name = makes.as_os_str().to_owned();
    name.push(".done");
    PathBuf::from(name)
}

/// Removes what an earlier run left at `makes`: a file or tree that no marker vouches for.
fn remove_stale(makes: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(makes) {
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(makes),
        Ok(_) => std::fs::remove_file(makes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The tool as the file it really is, resolved through every link now, just before it is started:
/// it must lie in the runtime's directory (resolved the same way) and be a file.
fn tool_path(step: usize, runtime_dir: &Path, tool: &str) -> Result<PathBuf, PrepareError> {
    let outside = || PrepareError::ToolOutside {
        step,
        tool: tool.to_owned(),
    };
    let root = runtime_dir.canonicalize().map_err(|_| outside())?;
    let path = runtime_dir
        .join(tool)
        .canonicalize()
        .map_err(|_| outside())?;
    if path.starts_with(&root) && path.is_file() {
        Ok(path)
    } else {
        Err(outside())
    }
}

#[cfg(test)]
mod tests;
