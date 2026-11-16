//! Installing an `InstallSource::SourceBuild` plan: a pinned source tree compiled on this PC with
//! the PC's own tools, for an engine whose makers publish no binary for this system.
//!
//! `install` judges the PC first (`toolchain::resolve`: CMake, Ninja, a C++ compiler, the CUDA
//! Toolkit, development libraries) and fetches nothing when a tool is missing or too old. The
//! plan's parts are then fetched, verified and unpacked by `parts::stage_parts` into a **build
//! folder** of the job's staging (`<stage>/build/payload`), never published. Every step of the
//! plan is one run of the PC's `cmake` as an owned child with its own deadline. A cancel, and a step
//! past its deadline, end the child's whole **family** (`ending`): `ninja` puts each compile job in a
//! process group of its own, so the jobs are noted, sent SIGTERM and, after a grace, SIGKILLed with
//! the group, and no `ninja` or compiler survives to write into the stage. Only the plan's `outputs` are
//! moved from the build folder into the runtime (`<stage>/payload`), which is then audited, checked
//! for its program and required files, and run through the plan's checks. The caller publishes
//! `<stage>/payload` and removes the stage, so the source and every object file are gone after a
//! success, a failure and a cancel alike.
//!
//! The job log is opened **once**, here, and handed down: `JobLog::open` empties the file, so a
//! check that opened it again would erase the compiler's output. Two placeholders are expanded in
//! a step's arguments, `{work}` (the build folder) and `{nvcc}` (the compiler that was found), in
//! one pass and as whole substrings; nothing else is expanded and nothing goes through a shell.
//! Start at [`install`]; [`validate`] judges a plan on paper.
use super::ending::{BUILD_GRACE, Ending};
use super::toolchain::{self, Places};
use super::{
    ArchiveError, JobLog, Scratch, Site, links, make_executable, parts, run_checked,
    validate_payload, validate_relative,
};
use crate::platform::fs::private_directory;
use crate::product::glibcxx::{GlibcxxError, Version};
use crate::product::jobs::JobHandle;
use crate::product::types::{
    ArchivePart, BuildLibrary, BuildNeeds, BuildOutput, BuildStep, InstallPlan, InstallSource,
    JobStage,
};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The folder of the stage the sources are unpacked and built in.
const BUILD_FOLDER: &str = "build";
/// The folder of the stage the compilers put their temporary files in (`TMPDIR`): the data disk, not
/// a small `/tmp`.
const TEMP_FOLDER: &str = ".tmp";
/// The longest one step of a plan may be given: six hours.
const MAX_STEP_SECONDS: u64 = 6 * 60 * 60;

/// Why a build could not be made.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BuildError {
    /// Programs the build needs that this PC does not have, by name.
    #[error("building this engine needs tools that are missing on this PC: {}", missing.join(", "))]
    ToolsMissing { missing: Vec<String> },
    /// A tool is older than the plan's minimum; `found` names the tool and its version.
    #[error("{found} is too old to build this engine; version {wanted} or newer is needed")]
    ToolTooOld { found: String, wanted: String },
    /// The CUDA compiler is in a span of builds that makes faulty code for this PC's card. `found`
    /// and `wanted` are builds of `nvcc` (the `V` of `nvcc --version`), which are not the version of
    /// the toolkit: 13.2.86 is the build of CUDA 13.2.2.
    #[error(
        "the CUDA compiler nvcc {found} makes faulty code for this PC's card; a toolkit whose nvcc is {wanted} or newer is needed"
    )]
    CompilerRefused { found: String, wanted: String },
    /// `pkg-config` modules the build links that this PC does not have, by name.
    #[error("building this engine needs development libraries that are missing on this PC: {}", missing.join(", "))]
    LibrariesMissing { missing: Vec<String> },
    #[error("{tool} did not say which version it is")]
    VersionUnreadable { tool: &'static str },
    #[error("run {tool}: {source}")]
    Probe {
        tool: &'static str,
        #[source]
        source: io::Error,
    },
    /// A version of the plan's `needs` is not a version.
    #[error(transparent)]
    Version(#[from] GlibcxxError),
    /// A step of the build ended without success; `source` says how.
    #[error("build step \"{label}\" failed: {source}")]
    StepFailed {
        label: String,
        #[source]
        source: Box<ArchiveError>,
    },
    #[error("build step \"{label}\" did not finish within {seconds} seconds")]
    StepTimedOut { label: String, seconds: u64 },
    /// An output of the plan is not in the build folder after the last step.
    #[error("the build did not make {}", path.display())]
    OutputMissing { path: PathBuf },
}

impl BuildError {
    /// The stable code of the causes the window words in its own language (`engines.fault.*`).
    pub(crate) fn fault_code(&self) -> Option<&'static str> {
        match self {
            Self::ToolsMissing { .. } => Some("build_tools_missing"),
            Self::ToolTooOld { .. } => Some("build_tool_old"),
            Self::CompilerRefused { .. } => Some("build_compiler_refused"),
            Self::LibrariesMissing { .. } => Some("build_libraries_missing"),
            Self::StepFailed { .. } => Some("build_failed"),
            Self::StepTimedOut { .. } => Some(super::InstallFault::TimedOut.code()),
            _ => None,
        }
    }
}

/// Refuses a `SourceBuild` plan that is incomplete or unsafe before anything is fetched. Any other
/// kind of plan passes: its own rules are in `validate_plan`.
pub(super) fn validate(plan: &InstallPlan) -> Result<(), ArchiveError> {
    let InstallSource::SourceBuild {
        parts: sources,
        needs,
        steps,
        outputs,
        executable,
        required_files,
        checks,
    } = &plan.source
    else {
        return Ok(());
    };
    if sources.is_empty() || steps.is_empty() || outputs.is_empty() || checks.is_empty() {
        return Err(ArchiveError::PlanIncomplete);
    }
    if sources.len() > parts::MAX_PARTS {
        return Err(ArchiveError::TooManyParts);
    }
    sources.iter().try_for_each(parts::validate_part)?;
    validate_needs(needs)?;
    steps.iter().try_for_each(validate_step)?;
    for output in outputs {
        validate_relative(&output.from)?;
        validate_relative(&output.to)?;
    }
    validate_relative(executable)?;
    required_files
        .iter()
        .try_for_each(|path| validate_relative(path))?;
    checks.iter().try_for_each(parts::validate_check)
}

fn validate_needs(needs: &BuildNeeds) -> Result<(), ArchiveError> {
    needs.cmake.parse::<Version>()?;
    needs.cuda.parse::<Version>()?;
    if let Some(span) = &needs.cuda_refused
        && span.from.parse::<Version>()? >= span.below.parse::<Version>()?
    {
        return Err(ArchiveError::PlanIncomplete);
    }
    needs.libraries.iter().try_for_each(validate_library)
}

/// A module name `pkg-config` takes as a module and never as an option.
fn validate_library(library: &BuildLibrary) -> Result<(), ArchiveError> {
    let module = &library.module;
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte);
    if module.is_empty() || module.starts_with('-') || !module.bytes().all(plain) {
        return Err(ArchiveError::PlanIncomplete);
    }
    library
        .minimum
        .iter()
        .try_for_each(|minimum| minimum.parse::<Version>().map(|_| ()))?;
    Ok(())
}

fn validate_step(step: &BuildStep) -> Result<(), ArchiveError> {
    let unsafe_text = |text: &str| text.contains(['\0', '\n', '\r']);
    if step.label.trim().is_empty()
        || unsafe_text(&step.label)
        || step.args.iter().any(|arg| arg.contains('\0'))
        || !(1..=MAX_STEP_SECONDS).contains(&step.seconds)
    {
        return Err(ArchiveError::PlanIncomplete);
    }
    Ok(())
}

/// One build in progress: the tools it runs, the folder it is made in, the folder the tools put
/// their temporary files in, and the job's log, opened once.
struct Build<'a> {
    tools: toolchain::Toolchain,
    work: PathBuf,
    temp: PathBuf,
    log: Option<&'a JobLog>,
    /// The `PATH` the steps run with, when it is not the one this process has: the toolkit's own
    /// folder first, for a toolkit that was found outside `PATH`.
    path: Option<OsString>,
}

impl Build<'_> {
    fn note(&self, line: &str) {
        if let Some(log) = self.log {
            log.note(line);
        }
    }

    /// The environment a step is given beside `TMPDIR`: only the `PATH` of [`Self::path`].
    fn environment(&self) -> Vec<(&'static str, Option<&OsStr>)> {
        self.path
            .iter()
            .map(|path| ("PATH", Some(path.as_os_str())))
            .collect()
    }

    fn scratch<'s>(&'s self, env: &'s [(&'s str, Option<&'s OsStr>)]) -> Scratch<'s> {
        Scratch {
            log: self.log,
            temp: Some(&self.temp),
            env,
            ending: Ending::Family { grace: BUILD_GRACE },
        }
    }
}

/// The `PATH` for the steps of a build whose `nvcc` is in `toolkit_bin`, a folder `PATH` does not
/// name: that folder, then the folders this process has. `None` when `nvcc` is on `PATH` already
/// (nothing to add), or when the folders cannot be written as one `PATH` (a name with a `:`).
fn path_with_toolkit(toolkit_bin: Option<&Path>) -> Option<OsString> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let folders =
        std::iter::once(toolkit_bin?.to_path_buf()).chain(std::env::split_paths(&inherited));
    std::env::join_paths(folders).ok()
}

/// Builds the plan's sources on the PC named by `places` and returns the payload directory: the
/// plan's outputs, checked. The stage is the caller's to remove, whatever the result.
pub(super) fn install(
    plan: &InstallPlan,
    site: &Site<'_>,
    job: &JobHandle,
    places: &Places,
) -> Result<PathBuf, ArchiveError> {
    let InstallSource::SourceBuild {
        parts: sources,
        needs,
        steps,
        outputs,
        executable,
        required_files,
        checks,
    } = &plan.source
    else {
        return Err(ArchiveError::NotAnArchivePlan);
    };
    job.check_cancelled()?;
    // Opened once: every tool of this install writes into it, and none may empty it again.
    let log = JobLog::open(job)?;
    let tools = toolchain::resolve(needs, places)?;
    let temp = site.stage.join(TEMP_FOLDER);
    private_directory(&temp)?;
    let build = Build {
        work: stage_sources(sources, site, job)?,
        temp,
        path: path_with_toolkit(tools.toolkit_bin.as_deref()),
        tools,
        log: log.as_ref(),
    };
    build.note(&build.tools.describe());
    if let (Some(bin), Some(_)) = (&build.tools.toolkit_bin, &build.path) {
        build.note(&format!(
            "nvcc is not on PATH: {} is put first on the PATH of the build steps",
            bin.display()
        ));
    }
    run_steps(steps, &build, job)?;
    let payload = site.stage.join("payload");
    std::fs::create_dir(&payload)?;
    collect(outputs, &build.work, &payload)?;
    links::audit(&payload)?;
    validate_payload(&payload, executable, required_files)?;
    make_executable(&payload.join(executable))?;
    parts::run_checks(&payload, checks, job, build.log)?;
    Ok(payload)
}

/// Fetches, verifies and unpacks the parts below `<stage>/build/payload`, which is the build folder.
fn stage_sources(
    sources: &[ArchivePart],
    site: &Site<'_>,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    let folder = site.stage.join(BUILD_FOLDER);
    std::fs::create_dir(&folder)?;
    parts::stage_parts(sources, &Site::new(&folder, site.cache), job)
}

/// Runs the steps in order, each as one `cmake` with its own deadline; the first that fails ends
/// the build and is named.
fn run_steps(steps: &[BuildStep], build: &Build<'_>, job: &JobHandle) -> Result<(), ArchiveError> {
    let names = Names::of(&build.work, &build.tools.nvcc);
    let environment = build.environment();
    for (index, step) in steps.iter().enumerate() {
        job.check_cancelled()?;
        let turn = format!("{} of {}", index + 1, steps.len());
        // Clears the figures of the last download: a build has no bytes, no rate, no time left.
        job.progress(
            JobStage::Building,
            0,
            None,
            format!("{} ({turn})", step.label),
        );
        let args = step
            .args
            .iter()
            .map(|arg| names.expand(arg))
            .collect::<Vec<_>>();
        build.note(&format!("Build step {turn}: {}", step.label));
        build.note(&format!(
            "Running {} {}",
            build.tools.cmake.display(),
            args.join(" ")
        ));
        let started = Instant::now();
        let deadline = Duration::from_secs(step.seconds);
        let scratch = build.scratch(&environment);
        let result = run_checked(&build.tools.cmake, &args, deadline, job, scratch);
        let outcome = result
            .as_ref()
            .map_or_else(ToString::to_string, |()| "OK".into());
        build.note(&format!(
            "Step finished after {} s: {outcome}",
            started.elapsed().as_secs()
        ));
        result.map_err(|error| in_step(error, step))?;
    }
    Ok(())
}

/// `error` with the step it happened in, except a cancel, which is not a failure of the step.
fn in_step(error: ArchiveError, step: &BuildStep) -> ArchiveError {
    let label = step.label.clone();
    match error {
        ArchiveError::Cancelled(_) => error,
        ArchiveError::DidNotFinish { seconds, .. } => {
            BuildError::StepTimedOut { label, seconds }.into()
        }
        other => BuildError::StepFailed {
            label,
            source: Box::new(other),
        }
        .into(),
    }
}

/// The two names a step's arguments may use, as text.
struct Names {
    work: String,
    nvcc: String,
}

impl Names {
    fn of(work: &Path, nvcc: &Path) -> Self {
        Self {
            work: work.to_string_lossy().into_owned(),
            nvcc: nvcc.to_string_lossy().into_owned(),
        }
    }

    /// `text` with `{work}` and `{nvcc}` replaced, in one pass: a path that happens to contain the
    /// other name is not expanded again.
    fn expand(&self, text: &str) -> String {
        let mut expanded = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('{') {
            expanded.push_str(&rest[..at]);
            let (value, after) = self.name_at(&rest[at..]);
            expanded.push_str(value);
            rest = after;
        }
        expanded.push_str(rest);
        expanded
    }

    /// What the text `tail`, which starts with `{`, begins with: the value of the name it spells
    /// and the text after it, or the brace itself and the text after that.
    fn name_at<'a>(&'a self, tail: &'a str) -> (&'a str, &'a str) {
        if let Some(after) = tail.strip_prefix("{work}") {
            (&self.work, after)
        } else if let Some(after) = tail.strip_prefix("{nvcc}") {
            (&self.nvcc, after)
        } else {
            ("{", &tail[1..])
        }
    }
}

/// Moves each output from the build folder to its place in the runtime. Both sit below the stage,
/// so a move never copies. A name already taken in the runtime is refused instead of replaced.
fn collect(outputs: &[BuildOutput], work: &Path, payload: &Path) -> Result<(), ArchiveError> {
    outputs
        .iter()
        .try_for_each(|output| move_output(output, work, payload))
}

fn move_output(output: &BuildOutput, work: &Path, payload: &Path) -> Result<(), ArchiveError> {
    let (from, to) = (work.join(&output.from), payload.join(&output.to));
    links::admit(work, &output.from, links::Entry::Leaf)?;
    links::admit(payload, &output.to, links::Entry::Leaf)?;
    match std::fs::symlink_metadata(&from) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(BuildError::OutputMissing {
                path: output.from.clone(),
            }
            .into());
        }
        Err(error) => return Err(error.into()),
    }
    if std::fs::symlink_metadata(&to).is_ok() {
        return Err(ArchiveError::EntryExists {
            name: output.to.display().to_string(),
        });
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&from, &to)?;
    Ok(())
}
