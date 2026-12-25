//! Installing a Python engine into an isolated environment from its hash lock.
//!
//! The steps, each one noted in the job's log (`job_log`) with the tool's own output after it:
//! ask the interpreter which Python it is and refuse one the engine has no wheels for; create the
//! environment with `venv`; write the lock into it; `pip install --require-hashes --no-deps
//! --only-binary=:all:` the lock, which installs exactly the listed files and nothing the index
//! might offer instead; import the engine as the plan says. A step that fails is read back from
//! the log (`InstallFault::classify`) into the cause the error carries.
//!
//! Start at [`install`]. The environment is built where it is staged and moved into place after
//! the install. Its console scripts (`bin/vllm`) name the staged path in their first line, so
//! `relocate` rewrites them to start the `python` beside them before the environment is checked;
//! the registration then runs the program the engine's adapter launches (`bin/vllm` for vLLM,
//! `bin/python` for FreeToken, which starts its server with `python -c`).
use super::job_log::JobLog;
use super::relocate::make_relocatable;
use super::{
    ArchiveError, InstallFault, PythonStep, Scratch, Site, parts, python_in, run_checked,
    validate_payload,
};
use crate::platform::fs::{Mode, private_directory, write_atomic};
use crate::platform::process::spawn_owned;
use crate::product::jobs::JobHandle;
use crate::product::recipes::python_lock::{self, PythonLock};
use crate::product::recipes::windows_python;
use crate::product::types::{InstallPlan, InstallSource, JobStage};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The folder of the stage that the tools' temporary files go to (`TMPDIR`); removed when the install
/// has finished.
const TEMP_FOLDER: &str = ".tmp";
/// Where pip keeps the packages that arrived whole: in the download cache of this app, so that an
/// install that failed or was cancelled does not fetch gigabytes again, and gone when one succeeds.
const PACKAGE_CACHE: &str = "PIP_CACHE_DIR";
/// The file the lock is written to in the environment: a record of what was installed.
const LOCK_FILE: &str = "ib-requirements.lock";
const ASK_VERSION: Duration = Duration::from_secs(30);
const MAKE_ENVIRONMENT: Duration = Duration::from_secs(180);
/// The longest an install of the packages may take: several gigabytes on a slow line (5 GB at
/// 1 Mbit/s are eleven hours). A line that is dead ends sooner, by pip's own timeouts, and the
/// person can cancel at any time.
const INSTALL_PACKAGES: Duration = Duration::from_secs(12 * 3600);
/// The longest the engine's import check may take: the first import compiles thousands of files.
const IMPORT_CHECK: Duration = Duration::from_secs(300);

/// Installs the Python engine of `plan` into `stage` and returns `stage`.
pub(super) fn install(
    plan: &InstallPlan,
    site: &Site<'_>,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    let InstallSource::PythonEnvironment {
        python,
        lock,
        executable,
        ..
    } = &plan.source
    else {
        return Err(ArchiveError::NotAPythonPlan);
    };
    let lock = python_lock::by_reference(lock).ok_or_else(|| ArchiveError::LockUnknown {
        id: lock.id.clone(),
    })?;
    if let Some(bootstrap) = windows_python::bootstrap(lock) {
        let payload = parts::stage_parts(&[bootstrap], site, job)?;
        let kept = site.cache.packages(&lock.id());
        install_portable(plan, &payload, lock, (job, &kept))?;
        site.cache.drop_packages(&kept);
        return Ok(payload);
    }
    let stage = site.stage;
    job.check_cancelled()?;
    let log = JobLog::open(job)?;
    // pip unpacks every wheel into a temporary folder, and a wheel of the CUDA libraries is
    // hundreds of megabytes: the folder is one of the stage's, on the disk the engine is kept on.
    let temp = stage.join(TEMP_FOLDER);
    private_directory(&temp)?;
    site.cache.prepare()?;
    let kept = site.cache.packages(&lock.id());
    let env = [(PACKAGE_CACHE, Some(kept.as_os_str()))];
    let tools = Scratch {
        log: log.as_ref(),
        temp: Some(&temp),
        env: &env,
        ..Scratch::default()
    };
    note(tools.log, &format!("{} from {}", plan.label, lock.id()));
    check_python(python, lock, tools.log)?;
    job.check_cancelled()?;
    make_environment(python, stage, job, tools)?;
    let interpreter = python_in(stage);
    if !interpreter.is_file() {
        return Err(ArchiveError::InterpreterMissing { path: interpreter });
    }
    install_packages(&interpreter, stage, lock, job, tools)?;
    let scripts = make_relocatable(stage)?;
    note(
        tools.log,
        &format!("{scripts} scripts start the python beside them"),
    );
    validate_payload(stage, executable, &[])?;
    check_import(&interpreter, plan, job, tools)?;
    // What a failed install leaves is removed with the stage; a finished one must not take it along.
    std::fs::remove_dir_all(&temp)?;
    site.cache.drop_packages(&kept);
    Ok(stage.to_path_buf())
}

fn install_portable(
    plan: &InstallPlan,
    payload: &Path,
    lock: &PythonLock,
    (job, kept): (&JobHandle, &Path),
) -> Result<(), ArchiveError> {
    let log = JobLog::open(job)?;
    let temp = payload.join(TEMP_FOLDER);
    private_directory(&temp)?;
    let env = [(PACKAGE_CACHE, Some(kept.as_os_str()))];
    let tools = Scratch {
        log: log.as_ref(),
        temp: Some(&temp),
        env: &env,
        ..Scratch::default()
    };
    let interpreter = payload.join(windows_python::PYTHON);
    validate_payload(payload, Path::new(windows_python::PYTHON), &[])?;
    check_python(&interpreter, lock, tools.log)?;
    let ensurepip = ["-I", "-m", "ensurepip"].map(String::from);
    step(
        run_checked(&interpreter, &ensurepip, MAKE_ENVIRONMENT, job, tools),
        PythonStep::Environment,
        tools.log,
    )?;
    install_packages(&interpreter, payload, lock, job, tools)?;
    install_newer(&interpreter, plan, job, tools)?;
    check_import(&interpreter, plan, job, tools)?;
    std::fs::remove_dir_all(temp)?;
    Ok(())
}

fn note(log: Option<&JobLog>, line: &str) {
    if let Some(log) = log {
        log.note(line);
    }
}

/// Runs `python` once to ask which Python it is: the engine's wheels exist for a range, and a
/// newer interpreter would fail deep inside pip.
fn check_python(
    python: &Path,
    lock: &PythonLock,
    log: Option<&JobLog>,
) -> Result<(), ArchiveError> {
    let mut command = Command::new(python);
    command
        .args([
            "-I",
            "-c",
            "import sys; print('%d.%d' % sys.version_info[:2])",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let run = |source| ArchiveError::Run {
        program: python.to_path_buf(),
        source,
    };
    let output = spawn_owned(&mut command)
        .map_err(run)?
        .output_within(&[], ASK_VERSION)
        .map_err(run)?;
    let found = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    note(log, &format!("interpreter: Python {found}"));
    let minor = found
        .strip_prefix("3.")
        .and_then(|minor| minor.parse::<u8>().ok());
    if output.status.success() && minor.is_some_and(|minor| lock.python.contains(minor)) {
        return Ok(());
    }
    Err(ArchiveError::PythonVersion {
        found: if found.is_empty() { "?".into() } else { found },
        wanted: lock.python.words(),
    })
}

fn make_environment(
    python: &Path,
    stage: &Path,
    job: &JobHandle,
    tools: Scratch<'_>,
) -> Result<(), ArchiveError> {
    job.running(
        JobStage::Installing,
        "Creating an isolated Python environment",
    );
    note(tools.log, "creating the environment");
    let args = [
        "-I".to_owned(),
        "-m".to_owned(),
        "venv".to_owned(),
        stage.as_os_str().to_string_lossy().into_owned(),
    ];
    step(
        run_checked(python, &args, MAKE_ENVIRONMENT, job, tools),
        PythonStep::Environment,
        tools.log,
    )
}

fn install_packages(
    interpreter: &Path,
    stage: &Path,
    lock: &PythonLock,
    job: &JobHandle,
    tools: Scratch<'_>,
) -> Result<(), ArchiveError> {
    let file = stage.join(LOCK_FILE);
    write_atomic(&file, lock.text.as_bytes(), Mode::Private)?;
    job.progress(
        JobStage::Installing,
        0,
        None,
        "Installing the packages; this can take several minutes",
    );
    note(
        tools.log,
        &format!("installing {} packages from the lock", lock.package_count()),
    );
    let mut args: Vec<String> = [
        "-I",
        "-m",
        "pip",
        "install",
        "--disable-pip-version-check",
        "--no-input",
        "--progress-bar",
        "off",
        "--require-hashes",
        "--no-deps",
        "--only-binary=:all:",
        "-r",
    ]
    .map(str::to_owned)
    .into();
    args.push(file.as_os_str().to_string_lossy().into_owned());
    step(
        run_checked(interpreter, &args, INSTALL_PACKAGES, job, tools),
        PythonStep::Packages,
        tools.log,
    )
}

/// Installs the wheels of a release newer than the lock over the locked packages (a plan of
/// `windows_python::release_plan`), and what they ask for that the lock does not hold.
fn install_newer(
    interpreter: &Path,
    plan: &InstallPlan,
    job: &JobHandle,
    tools: Scratch<'_>,
) -> Result<(), ArchiveError> {
    let InstallSource::PythonEnvironment { packages, .. } = &plan.source else {
        return Err(ArchiveError::NotAPythonPlan);
    };
    let wheels = packages
        .iter()
        .filter(|package| windows_python::is_release_wheel(&plan.backend, package));
    let wheels: Vec<String> = wheels.cloned().collect();
    if wheels.is_empty() {
        return Ok(());
    }
    note(tools.log, &format!("installing {}", wheels.join(", ")));
    let mut args: Vec<String> = [
        "-I",
        "-m",
        "pip",
        "install",
        "--disable-pip-version-check",
        "--no-input",
        "--progress-bar",
        "off",
        "--only-binary=:all:",
    ]
    .map(str::to_owned)
    .into();
    if let Some(index) = windows_python::torch_index(&wheels) {
        args.extend(["--extra-index-url".to_owned(), index]);
    }
    args.extend(wheels);
    step(
        run_checked(interpreter, &args, INSTALL_PACKAGES, job, tools),
        PythonStep::Packages,
        tools.log,
    )
}

/// Runs the plan's check against the new environment: it imports the engine, and starts no model.
fn check_import(
    interpreter: &Path,
    plan: &InstallPlan,
    job: &JobHandle,
    tools: Scratch<'_>,
) -> Result<(), ArchiveError> {
    job.running(JobStage::Validating, "Checking the staged backend");
    note(tools.log, "checking the engine");
    let mut args = vec!["-I".to_owned()];
    args.extend(plan.validation_args.iter().cloned());
    let checked = run_checked(interpreter, &args, IMPORT_CHECK, job, tools);
    match step(checked, PythonStep::Check, tools.log) {
        Err(ArchiveError::PythonStep {
            step,
            fault: InstallFault::Failed,
        }) => Err(ArchiveError::PythonStep {
            step,
            fault: InstallFault::CheckFailed,
        }),
        other => other,
    }
}

/// A step's result with a failure of the tool turned into the cause its output states.
fn step(
    result: Result<(), ArchiveError>,
    step: PythonStep,
    log: Option<&JobLog>,
) -> Result<(), ArchiveError> {
    let fault = match result {
        Err(ArchiveError::ExitedWithStatus { .. }) => {
            InstallFault::classify(&log.map(JobLog::tail).unwrap_or_default())
        }
        Err(ArchiveError::DidNotFinish { .. }) => InstallFault::TimedOut,
        other => return other,
    };
    note(log, &format!("failed: {fault}"));
    Err(ArchiveError::PythonStep { step, fault })
}
