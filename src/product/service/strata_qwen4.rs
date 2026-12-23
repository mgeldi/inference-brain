//! Install the Qwen4 shape engine, its converted tokenizer and the tier's conversion for that
//! engine together on first use.

use super::ProductService;
use super::strata_qwen4_main::{Conversion, convert};
use crate::backends::strata_qwen4 as qwen;
use crate::control_error::Cause;
use crate::product::archive::{self, ToolLog};
use crate::product::jobs::JobHandle;
use crate::product::types::{JobStage, RuntimeOwnership, RuntimeRegistration};
use crate::product::{Cancelled, ProductError};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
enum QwenError {
    #[error(
        "Install or update the managed Strata runtime to add a Qwen4 native pack. An adopted runtime needs the Qwen4 engine and its converted tokenizer."
    )]
    Runtime,
    #[error("The Qwen4 component at {} is incomplete. Repair the managed Strata runtime.", .0.display())]
    Incomplete(PathBuf),
    #[error("Qwen4 needs {} as it was published; the file on this PC is another one or is not complete.", .0.display())]
    File(PathBuf),
}
fn failed(error: QwenError) -> ProductError {
    ProductError::Prepare(Cause::new(error))
}

/// The native host and the GGUF engine live in the same component. Only native packs need
/// the shared converted tokenizer and the conversion of their tier for the engine; a GGUF's
/// tokenizer comes from its own weights.
impl ProductService {
    pub(super) fn qwen4_prepare(
        &self,
        runtime: &str,
        pack: &Path,
        table: &Path,
        job: &JobHandle,
    ) -> Result<(), ProductError> {
        let (registration, component) = self.qwen4_component(runtime, job)?;
        let root = registration
            .runtime_dir
            .as_deref()
            .ok_or_else(|| failed(QwenError::Runtime))?;
        let build =
            qwen::build_of(pack).ok_or_else(|| failed(QwenError::File(pack.to_path_buf())))?;
        if tokenizer_ready(&component) && qwen::main_ready(pack, build) {
            return Ok(());
        }
        if registration.ownership != RuntimeOwnership::Managed
            || !root.starts_with(&self.inner.paths.runtimes)
        {
            return Err(failed(QwenError::Runtime));
        }
        let stage = self
            .inner
            .paths
            .staging
            .join(format!("qwen4-prepare-{}", job.id()));
        std::fs::create_dir_all(&stage)?;
        let what = Conversion {
            root,
            python: &registration.program,
            pack,
            table,
            build,
            result: stage.join("conversion.json"),
        };
        let result = self.publish_qwen4(&registration, &what, &stage, job);
        // best effort: preserve the first error from conversion or publication.
        let _ = std::fs::remove_dir_all(&stage);
        result
    }

    /// Makes what a start reads, under the operations lock: the tokenizer in the component, then
    /// the tier's conversion for the engine beside the pack.
    fn publish_qwen4(
        &self,
        registration: &RuntimeRegistration,
        what: &Conversion<'_>,
        stage: &Path,
        job: &JobHandle,
    ) -> Result<(), ProductError> {
        let component = qwen::component(what.root);
        let _guard = self.lock_operations();
        self.check_strata_runtime(registration)?;
        if !tokenizer_ready(&component) {
            tokenizer(what.root, what.python, stage, what.pack, job)?;
            job.check_cancelled()?;
            std::fs::rename(stage.join("tokenizer"), component.join("tokenizer"))?;
        }
        if !qwen::main_ready(what.pack, what.build) {
            convert(job, what)?;
        }
        Ok(())
    }

    /// The runtime `runtime` with the Qwen4 engine in it.
    pub(super) fn qwen4_component(
        &self,
        runtime: &str,
        job: &JobHandle,
    ) -> Result<(RuntimeRegistration, PathBuf), ProductError> {
        self.with_component(runtime, &super::strata_component::QWEN4, job)
    }
}

fn tokenizer_ready(dir: &Path) -> bool {
    [
        "vocab.json",
        "merges.txt",
        "token_type.json",
        "tokenizer.json",
        "chat_template.jinja",
    ]
    .iter()
    .all(|name| dir.join("tokenizer").join(name).is_file())
}

/// Use the released Control's own checked tokenizer loader. `own=True` disables upstream downloads.
fn tokenizer(
    root: &Path,
    python: &Path,
    payload: &Path,
    pack: &Path,
    job: &JobHandle,
) -> Result<(), ProductError> {
    const CONVERT: &str = "import sys\nfrom pathlib import Path\nroot, model, stage = map(Path, sys.argv[1:])\nsys.path.insert(0, str(root))\nimport setup\nif not setup.qwen4_tokenizer_dir(model, stage / 'tokenizer', None, own=True):\n    sys.exit('Put the four released Qwen4 tokenizer files in tokenizer/ beside the pack.')";
    let args = [
        "-I".into(),
        "-B".into(),
        "-c".into(),
        CONVERT.into(),
        root.to_string_lossy().into_owned(),
        pack.to_string_lossy().into_owned(),
        payload.to_string_lossy().into_owned(),
    ];
    job.running(JobStage::Preparing, "Preparing the Qwen4 tokenizer");
    ToolLog::open(job)?.run(python, &args, Duration::from_secs(120), job)?;
    if !tokenizer_ready(payload) {
        return Err(failed(QwenError::Incomplete(payload.into())));
    }
    Ok(())
}

/// An own-file add has no Hub manifest: a released file must have its released bytes. An edited pack
/// has no released digest, so its length and header must be those of its tier.
pub(super) fn verify_local(
    draft: &crate::product::types::ModelDraft,
    verified: Option<&str>,
    job: &JobHandle,
) -> Result<(), ProductError> {
    let pack = &draft.artifact;
    let table = crate::product::setup_fault::qwen4_table(pack, &draft.fields);
    if !matches!(
        table.file_name().and_then(|name| name.to_str()),
        Some("Qwen4-35B-A3B-PLE-Q4.gguf" | "Qwen4-35B-A3B-PLE-Q8_0.gguf")
    ) {
        return Err(failed(QwenError::File(table)));
    }
    let mtp = pack.with_file_name(qwen::MTP_FILE);
    let paths = [(pack.clone(), verified), (table, None)]
        .into_iter()
        .chain(mtp.is_file().then_some((mtp, None)));
    for (path, known) in paths {
        let Some((size, hash)) = qwen::pin(&path) else {
            if path == *pack && qwen::whole_pack(pack) {
                continue;
            }
            return Err(failed(QwenError::File(path)));
        };
        let file = crate::platform::fs::open_regular_within(&path, size)
            .map_err(|_| failed(QwenError::File(path.clone())))?;
        if file.metadata()?.len() != size {
            return Err(failed(QwenError::File(path)));
        }
        let digest = match known {
            Some(d) => d.to_owned(),
            None => archive::digest_of(file, || job.is_cancelled())?.ok_or(Cancelled)?,
        };
        if !digest.eq_ignore_ascii_case(hash) {
            return Err(failed(QwenError::File(path)));
        }
    }
    Ok(())
}
