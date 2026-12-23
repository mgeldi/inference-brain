//! Convert a Qwen4 `.strata` tier for the main `strata` engine with the installed Control's own
//! converter. The engine of the Qwen4 component reads that conversion and no longer the
//! `.strata` file: the dense GGUF, the engine pack with its tokenizer, the expert profile and the
//! draft layer's runtime directory, all in `main/<tier>/` of the pack's conversion folder. Every download and
//! package install of the Control's setup is refused while it runs, and its outcome comes back as
//! one typed reason.

use crate::backends::strata_qwen4 as qwen;
use crate::control_error::Cause;
use crate::product::ProductError;
use crate::product::archive::{Env, Tool, ToolLog};
use crate::product::jobs::JobHandle;
use crate::product::types::JobStage;
use serde::Deserialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What one conversion is made from: the Control's root and interpreter, the tier's pack and
/// lookup table, its name, and the file its outcome is written to.
pub(super) struct Conversion<'a> {
    pub(super) root: &'a Path,
    pub(super) python: &'a Path,
    pub(super) pack: &'a Path,
    pub(super) table: &'a Path,
    pub(super) build: &'a str,
    pub(super) result: PathBuf,
}

#[derive(Debug, thiserror::Error)]
enum ConvertError {
    #[error(
        "Converting {} for the Strata engine needs more free space on the models drive: {message}",
        .pack.display()
    )]
    Space { pack: PathBuf, message: String },
    #[error("Strata could not convert {} for its engine: {message}", .pack.display())]
    Failed { pack: PathBuf, message: String },
    #[error(
        "Strata did not make the whole conversion of {} at {}",
        .pack.display(),
        .dir.display()
    )]
    Incomplete { pack: PathBuf, dir: PathBuf },
    #[error(
        "Strata ended the conversion of {} without a reason; its log is in the job",
        .pack.display()
    )]
    Silent { pack: PathBuf },
}

#[derive(Deserialize)]
struct Outcome {
    ok: bool,
    reason: Option<String>,
    message: Option<String>,
}

fn failed(error: ConvertError) -> ProductError {
    ProductError::Prepare(Cause::new(error))
}

/// Runs the conversion of `what` and checks what it made. The Control skips a step that is
/// already current, so a conversion that was interrupted goes on where it stopped.
pub(super) fn convert(job: &JobHandle, what: &Conversion<'_>) -> Result<(), ProductError> {
    let args = [
        "-I".into(),
        "-B".into(),
        "-c".into(),
        include_str!("strata_qwen4_main.py").into(),
        what.root.display().to_string(),
        what.pack.display().to_string(),
        what.table.display().to_string(),
        qwen::component(what.root).display().to_string(),
        what.build.to_owned(),
        what.result.display().to_string(),
        qwen::conversions(what.pack).display().to_string(),
    ];
    // The Control's own install mode: its preparation tools run, nothing else does.
    let install = OsStr::new("1");
    let env: Env<'_> = &[("STRATA_CONTROL_INSTALL", Some(install))];
    let tool = Tool {
        path: what.python,
        args: &args,
        timeout: Duration::from_secs(3600),
        env,
    };
    job.running(
        JobStage::Preparing,
        "Converting the Qwen4 pack for the Strata engine",
    );
    let ran = ToolLog::open(job)?.run_tool(&tool, job);
    if qwen::main_ready(what.pack, what.build) {
        return Ok(());
    }
    let pack = what.pack.to_path_buf();
    let Some(done) = outcome(&what.result) else {
        return Err(ran.map_or_else(Into::into, |()| failed(ConvertError::Silent { pack })));
    };
    let message = done
        .message
        .unwrap_or_else(|| "Strata gave no reason".to_owned());
    Err(failed(match (done.ok, done.reason.as_deref()) {
        (true, _) => ConvertError::Incomplete {
            pack,
            dir: qwen::main_dir(what.pack, what.build),
        },
        (false, Some("disk")) => ConvertError::Space { pack, message },
        (false, _) => ConvertError::Failed { pack, message },
    }))
}

fn outcome(path: &Path) -> Option<Outcome> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}
