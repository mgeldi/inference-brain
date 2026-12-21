//! `ProductAction::PrepareModel`: the tool steps that make a downloaded model ready for its engine.
//! The action names a candidate and an installed runtime; the steps come from the candidate the
//! service loads itself (`pairs::runs`), never from the caller. Each step is a script below the
//! runtime's directory, run with that runtime's Python as an owned child with a deadline,
//! cancellation and the job's log (`archive::ToolLog`, one log for all steps). Nothing goes through
//! a shell: every argument is one argv element.
//!
//! A step is done when the file it makes exists **and** its marker `<makes>.done` does: the marker
//! is written, atomically, only after the tool succeeded and made the file, so a run that was
//! aborted or timed out leaves a file that is removed and made again, not one that counts. A step
//! whose file lies in a folder the launch checks (`Run::members`: Strata's draft layers,
//! `rt/dense.txt` with `dense.bin` and `experts.bin`) is done only while the folder's files up to
//! its own are all there with bytes in them, as the launch asks, and runs again when one is gone or
//! empty (the folder was damaged after the setup).
//!
//! An optional step (`CandidatePrepare::optional`, they come last) that fails, or whose need
//! cannot be fetched, does not fail the preparation: the log says so, it and the optional steps
//! after it are left undone, and the next run asks them again. A cancel stays a cancel.
//!
//! A step gets the app's environment less the variables in [`REMOVED`], with which Strata's tools
//! would read another gguf-py, another revision or source of the MTP layers, or skip the check of
//! their digests: what a tool reads of these is what the product sets.
//!
//! A candidate whose steps need llama.cpp's gguf-py (`needs = ["gguf-py"]`) gets it from
//! `product::gguf_py`, pinned, and its steps get `STRATA_GGUF_PY` set to it. The setup fetches it
//! before the model download (`ProductAction::FetchPrepareNeeds`, [`ProductService::fetch_needs`]),
//! so that a missing need ends the setup before many gigabytes are taken; the preparation checks it
//! again before every step that needs it (a step may take an hour, and what Python imports must be
//! the pinned bytes when it starts) and fetches it when it is gone or changed, in the job's log.

use super::ProductService;
use super::actions::ActionResult;
use super::hf::model_target;
use crate::control_error::Cause;
use crate::platform::fs::{Mode, write_atomic};
use crate::product::ProductError;
use crate::product::ProductPaths;
use crate::product::archive::{ArchiveError, Env, Tool, ToolLog};
use crate::product::gguf_py::{self, GgufPyError};
use crate::product::jobs::JobHandle;
pub(super) use crate::product::pairs::marker_of;
use crate::product::pairs::{ExpandError, Offer, PrepareNeed, Run, places, runs};
use crate::product::types::JobStage;
use serde_json::json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one prepare step may run: packing a model takes a long time.
const STEP_DEADLINE: Duration = Duration::from_secs(3600);

/// The interpreter's flags: ignore `PYTHON*` variables and the user's site packages, and write no
/// bytecode (`-B`): a `__pycache__` in the checked gguf-py folder would be an entry its check
/// refuses.
const ISOLATED: [&str; 3] = ["-B", "-E", "-s"];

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
        tool: Box<str>,
        #[source]
        source: ArchiveError,
    },
    #[error(transparent)]
    Log(#[from] ArchiveError),
    #[error(transparent)]
    Need(#[from] GgufPyError),
}

/// What a request resolves to: the interpreter and the runtime it belongs to, and the steps.
struct Plan {
    program: PathBuf,
    runtime_dir: PathBuf,
    work: PathBuf,
    runs: Vec<Run>,
    /// Whether a step needs llama.cpp's gguf-py.
    gguf_py: bool,
}

impl ProductService {
    /// Runs the prepare steps of candidate `pair` with the Python of the installed runtime `runtime`.
    pub(super) fn prepare(&self, pair: &str, runtime: &str, job: &JobHandle) -> ActionResult {
        let offer = self.offer(pair).map_err(failed)?;
        if offer.is_strata_pack() {
            let pack = model_target(&self.inner.paths, &offer.repo, &offer.file)
                .map_err(|error| failed(PrepareError::Model(error.to_string())))?;
            let table = crate::backends::strata_qwen4::ple(&pack);
            self.qwen4_prepare(runtime, &pack, &table, job)?;
            return Ok((
                json!({"ran": 1}),
                "Prepared the Qwen4 component, tokenizer and engine conversion".into(),
            ));
        }
        let plan = self.plan(&offer, runtime).map_err(failed)?;
        let paths = &self.inner.paths;
        let gguf_py = steps_gguf_py(paths, plan.gguf_py);
        let env = environment(gguf_py.as_deref());
        let again = |log: &ToolLog| gguf_py::ensure(paths, job, Some(log)).map(drop);
        let python = Interpreter {
            program: &plan.program,
            flags: &ISOLATED,
            env: &env,
            before_step: plan.gguf_py.then_some(&again),
        };
        let done =
            prepare(&python, &plan.runtime_dir, &plan.work, &plan.runs, job).map_err(failed)?;
        let (ran, skipped, left) = (done.ran, done.skipped, done.left_out);
        let mut result = json!({"ran": ran, "skipped": skipped, "left_out": left});
        if let Some(why) = done.why {
            result["optional_failed"] = why.into();
        }
        Ok((
            result,
            format!(
                "Prepared the model: {ran} steps run, {skipped} already done, {left} optional left out"
            ),
        ))
    }

    /// Fetches what the prepare steps of candidate `pair` need, before its model is downloaded.
    pub(super) fn fetch_needs(&self, pair: &str, job: &JobHandle) -> ActionResult {
        let offer = self.offer(pair).map_err(failed)?;
        if !offer.needs(PrepareNeed::GgufPy) {
            return Ok((json!({}), "The preparation needs nothing more".into()));
        }
        let fetch = || -> Result<PathBuf, PrepareError> {
            let log = ToolLog::open(job)?;
            Ok(gguf_py::ensure(&self.inner.paths, job, Some(&log))?)
        };
        let folder = fetch().map_err(failed)?;
        let words = format!("llama.cpp's gguf-py is in {}", folder.display());
        Ok((json!({ "gguf_py": folder }), words))
    }

    /// The listed candidate `pair`, which must have prepare steps.
    fn offer(&self, pair: &str) -> Result<Offer, PrepareError> {
        let offers = self.inner.rankings.offers(&self.inner.paths.root);
        let offer = (offers.into_iter())
            .find(|offer| offer.id == pair)
            .ok_or_else(|| PrepareError::UnknownPair { id: pair.into() })?;
        if offer.prepares() || offer.is_strata_pack() {
            Ok(offer)
        } else {
            Err(PrepareError::NotPrepared { id: pair.into() })
        }
    }

    /// The candidate, the runtime and the places of the model; the engine of the runtime must be the
    /// candidate's.
    fn plan(&self, offer: &Offer, runtime: &str) -> Result<Plan, PrepareError> {
        let paths = &self.inner.paths;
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
                id: offer.id.clone(),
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
        let places = places(offer, &model).with_runtime(&runtime_dir);
        Ok(Plan {
            program: registration.program.clone(),
            work: places.work().to_path_buf(),
            runs: runs(offer, &places)?,
            runtime_dir,
            gguf_py: offer.any_step_needs(PrepareNeed::GgufPy),
        })
    }
}

/// The error of the job: a cancelled step is a cancellation, every other failure is kept whole.
pub(super) fn failed(error: PrepareError) -> ProductError {
    match error {
        PrepareError::Step {
            source: ArchiveError::Cancelled(cancelled),
            ..
        }
        | PrepareError::Need(GgufPyError::Cancelled(cancelled)) => {
            ProductError::Cancelled(cancelled)
        }
        other => ProductError::Prepare(Cause::new(other)),
    }
}

/// What a step is given of the environment: every variable of [`REMOVED`] taken away, and
/// `STRATA_GGUF_PY` set to `gguf_py` when there is one (set after its removal: the last word on a
/// variable is the one the step gets).
pub(super) fn environment(gguf_py: Option<&Path>) -> Vec<(&'static str, Option<&OsStr>)> {
    let mut env = (REMOVED.iter())
        .map(|name| (*name, None))
        .collect::<Vec<_>>();
    env.extend(gguf_py.map(|folder| ("STRATA_GGUF_PY", Some(folder.as_os_str()))));
    env
}

/// The gguf-py folder every step is given when any step, required or optional, needs it: its place
/// is fixed, and each step that needs it is preceded by the fetch that puts it there (`before_step`),
/// so a preparation whose only steps that need it are optional ones (the draft layers of a model set
/// up earlier) gives them the folder as well.
fn steps_gguf_py(paths: &ProductPaths, needed: bool) -> Option<PathBuf> {
    needed.then(|| gguf_py::folder(paths))
}

/// What a step needs to be in place, checked (and made good) right before it starts, and once before
/// the first step when a required step needs it.
pub(super) type BeforeStep<'a> = &'a dyn Fn(&ToolLog) -> Result<(), GgufPyError>;

/// How the interpreter is started: the program, the flags before the script, the environment and
/// the check that runs before every step that starts.
pub(super) struct Interpreter<'a> {
    pub(super) program: &'a Path,
    pub(super) flags: &'a [&'a str],
    pub(super) env: Env<'a>,
    pub(super) before_step: Option<BeforeStep<'a>>,
}

/// What a preparation did: the steps it ran, the steps an earlier run had done, and the optional
/// steps it left undone after one of them failed, with why: the step's tool and, for a tool that
/// failed, its own last words (`watch::tool_words`), raw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Prepared {
    pub(super) ran: usize,
    pub(super) skipped: usize,
    pub(super) left_out: usize,
    pub(super) why: Option<String>,
}

/// Runs the steps of `runs` in order with `python`. A required step stops the preparation when
/// its tool fails or does not make its file; an optional one that fails ends the optional steps.
pub(super) fn prepare(
    python: &Interpreter<'_>,
    runtime_dir: &Path,
    work: &Path,
    runs: &[Run],
    job: &JobHandle,
) -> Result<Prepared, PrepareError> {
    std::fs::create_dir_all(work).map_err(|source| PrepareError::Files {
        step: 0,
        path: work.to_path_buf(),
        source,
    })?;
    let log = ToolLog::open(job)?;
    // What a required step needs is made good before the first step runs, in the log the steps
    // write to (it is opened once: opening it again would discard the lines of the fetch).
    let required = |run: &Run| run.gguf_py && !run.optional;
    if let Some(check) = python.before_step.filter(|_| runs.iter().any(required)) {
        check(&log)?;
    }
    let mut done = Prepared {
        ran: 0,
        skipped: 0,
        left_out: 0,
        why: None,
    };
    for (index, run) in runs.iter().enumerate() {
        let step = index + 1;
        if run.done() {
            done.skipped += 1;
            continue;
        }
        match run_step(python, runtime_dir, (step, run), &log, job) {
            Ok(()) => done.ran += 1,
            Err(error) if run.optional && !cancelled(&error) => {
                log.note(&format!(
                    "step {step} ({}) is optional and failed: {error}. The model is ready without it \
                     and the optional steps after it; the next setup asks them again.",
                    run.tool
                ));
                done.left_out = runs.len() - index;
                done.why = Some(optional_words(run, &error, job));
                break;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(done)
}

/// Why the optional step `run` failed: its tool and the tool's own last words when it ran and
/// failed, else the product's sentence.
fn optional_words(run: &Run, error: &PrepareError, job: &JobHandle) -> String {
    let words = matches!(error, PrepareError::Step { .. })
        .then(|| watch::tool_words(&job.log_path()))
        .flatten()
        .unwrap_or_else(|| error.to_string());
    format!("{}: {words}", run.tool)
}

/// The last words the tool of the job's latest step wrote to the job's log, `None` when it wrote none.
pub(super) fn tool_words_of(job: &JobHandle) -> Option<String> {
    watch::tool_words(&job.log_path())
}

/// Whether `error` is a cancel, which no optional step swallows.
fn cancelled(error: &PrepareError) -> bool {
    matches!(
        error,
        PrepareError::Step {
            source: ArchiveError::Cancelled(_),
            ..
        } | PrepareError::Need(GgufPyError::Cancelled(_))
    )
}

/// Step `step` of the preparation: what an earlier run left of it is removed, its need is checked,
/// its tool runs, and its marker is written once it made its file.
fn run_step(
    python: &Interpreter<'_>,
    runtime_dir: &Path,
    (step, run): (usize, &Run),
    log: &ToolLog,
    job: &JobHandle,
) -> Result<(), PrepareError> {
    let files = |path: &Path| {
        let path = path.to_path_buf();
        move |source| PrepareError::Files { step, path, source }
    };
    let marker = marker_of(&run.makes);
    remove_stale(&run.makes).map_err(files(&run.makes))?;
    // A marker of an earlier run (the step runs again because a file beside `makes` is gone) must
    // not vouch for this one if it is cut short.
    remove_stale(&marker).map_err(files(&marker))?;
    if let Some(check) = python.before_step.filter(|_| run.gguf_py) {
        check(log)?;
    }
    if run.download_bytes.is_none() {
        // After any fetch before it (a step that fetched, or the gguf-py its need fetched just
        // now), this step prepares and shows no bytes.
        job.running(JobStage::Preparing, format!("Preparing with {}", run.tool));
    }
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
    watch::while_fetching(run, job, || log.run_tool(&tool, job)).map_err(|source| {
        PrepareError::Step {
            step,
            tool: run.tool.as_str().into(),
            source,
        }
    })?;
    if !run.makes.exists() {
        return Err(PrepareError::MakesMissing {
            step,
            tool: run.tool.clone(),
            path: run.makes.clone(),
        });
    }
    write_atomic(&marker, b"done\n", Mode::Private).map_err(files(&marker))?;
    Ok(())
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

mod watch;

#[cfg(all(test, unix))]
mod beside_tests;
#[cfg(test)]
mod strata_own_tests;
#[cfg(test)]
mod tests;
