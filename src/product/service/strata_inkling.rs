//! Install the pinned Inkling component on the first Inkling model add. Qwen keeps its own runtime.
//! The engine and converted official tokenizer publish together by a directory rename after all
//! downloads verify. An adopted runtime can supply the same layout and is never written here.

use super::{ProductService, prepare_model};
use crate::backends::strata_inkling::{self as ink, DIRECTORY, FLAG};
use crate::control_error::Cause;
use crate::product::archive::{self, ArchiveError, ToolLog};
use crate::product::fetch::{self, Terms};
use crate::product::jobs::JobHandle;
use crate::product::types::{
    ArchiveFormat, InstallPlan, InstallSource, JobStage, ModelDraft, ProductPlatform,
    RuntimeOwnership, RuntimeRegistration,
};
use crate::product::{Cancelled, ProductError};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TOKENIZER_COMMIT: &str = "5623ceb47d7a01db827460ce1c23e7818a75661b";
const TOKENIZER_FILES: [(&str, u64, &str); 2] = [
    (
        "tokenizer.json",
        26_178_678,
        "7f332727f9a3f093dd452a39cc978e6757627e5dad1b0673aa4e75174f236dd6",
    ),
    (
        "chat_template.jinja",
        6_868,
        "53a9035f3255945704b5857657cfb00c1165090c0641c4f782a0cbf268cc16dc",
    ),
];

#[derive(Debug, thiserror::Error)]
enum InklingError {
    #[error("this Inkling .strata pack requires a Strata runtime")]
    Backend,
    #[error("install or reinstall the managed Strata runtime to add this Inkling model")]
    Runtime,
    #[error(
        "the Strata Inkling component is incomplete at {0}; reinstall the managed Strata runtime"
    )]
    Incomplete(PathBuf),
    #[error(
        "this file is not one of the five released Inkling 2 Mini files supported by this Strata build"
    )]
    UnsupportedFile,
    #[error("the file does not contain a Strata model header")]
    Header,
}

fn refused(error: InklingError) -> ProductError {
    ProductError::Prepare(Cause::new(error))
}

impl ProductService {
    pub(super) fn inkling_draft(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
        verified: Option<&str>,
    ) -> Result<ModelDraft, ProductError> {
        if draft.backend != "strata" {
            return Err(refused(InklingError::Backend));
        }
        verify_model(&draft.artifact, verified, job)?;
        self.prepare_inkling_row(draft, job)
    }

    /// Prepare only after the file has been checked against the release table.
    pub(in crate::product::service) fn prepare_inkling_row(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
    ) -> Result<ModelDraft, ProductError> {
        self.inkling_component(&draft.runtime_id, job)?;
        let tokenizer = if crate::model_file::gguf::named_gguf(&draft.artifact) {
            Some(
                self.write_tokenizer(draft, job)
                    .map_err(prepare_model::failed)?,
            )
        } else {
            None
        };
        Ok(mark_row(draft, tokenizer.as_deref()))
    }

    /// Installs the Inkling engine and its tokenizer into the runtime `id` when it has none.
    pub(super) fn inkling_component(&self, id: &str, job: &JobHandle) -> Result<(), ProductError> {
        let runtime = self
            .registration_of(id)?
            .ok_or_else(|| refused(InklingError::Runtime))?;
        let (root, install) = self.inkling_runtime(&runtime)?;
        if let Some(variant) = install {
            self.install_inkling(&root.join(DIRECTORY), &runtime, variant, job)?;
        }
        Ok(())
    }

    /// Decide at preflight and again at add: installed components are only read. Install into
    /// a managed runtime from the matching upstream CUDA line, beside the Qwen engine.
    pub(super) fn inkling_runtime<'a>(
        &self,
        runtime: &'a RuntimeRegistration,
    ) -> Result<(&'a Path, Option<&'static str>), ProductError> {
        if runtime.backend != "strata" {
            return Err(refused(InklingError::Backend));
        }
        let root = runtime
            .runtime_dir
            .as_deref()
            .ok_or_else(|| refused(InklingError::Runtime))?;
        if !current_control(root) {
            return Err(refused(InklingError::Runtime));
        }
        let destination = root.join(DIRECTORY);
        if ready(&destination) {
            return Ok((root, None));
        }
        if destination.exists() {
            return Err(refused(InklingError::Incomplete(destination)));
        }
        if runtime.ownership != RuntimeOwnership::Managed
            || !root.starts_with(&self.inner.paths.runtimes)
        {
            return Err(refused(InklingError::Runtime));
        }
        let variant = component_variant(runtime).ok_or_else(|| refused(InklingError::Runtime))?;
        Ok((root, Some(variant)))
    }

    fn install_inkling(
        &self,
        destination: &Path,
        runtime: &RuntimeRegistration,
        variant: &str,
        job: &JobHandle,
    ) -> Result<(), ProductError> {
        let plan = plan(ProductPlatform::current(), variant)
            .ok_or_else(|| refused(InklingError::Runtime))?;
        let cache = archive::Cache::new(self.inner.paths.downloads.clone());
        let stage = self
            .inner
            .paths
            .staging
            .join(format!("inkling-{}", job.id()));
        let result = (|| {
            let site = archive::Site::new(&stage, &cache);
            let payload =
                archive::install_with(&plan, &site, job, self.inner.archive_fetch.as_ref())?;
            let root = destination
                .parent()
                .ok_or_else(|| refused(InklingError::Runtime))?;
            fetch_tokenizer_inputs(&payload, job)?;
            // Serialize the final conversion/publication with reinstall, rollback and removal.
            let _operation = self.lock_operations();
            let current = self
                .registration_of(&runtime.id)?
                .ok_or_else(|| refused(InklingError::Runtime))?;
            if current.runtime_dir != runtime.runtime_dir || current.source != runtime.source {
                return Err(refused(InklingError::Runtime));
            }
            tokenizer(&payload, &runtime.program, root, job)?;
            job.check_cancelled()?;
            match std::fs::rename(&payload, destination) {
                Ok(()) => Ok(()),
                Err(_) if ready(destination) => Ok(()),
                Err(_) if destination.exists() => {
                    Err(refused(InklingError::Incomplete(destination.to_owned())))
                }
                Err(error) => Err(error.into()),
            }
        })();
        // best effort: a cleanup failure must preserve the install result and its diagnostic.
        let _ = std::fs::remove_dir_all(&stage);
        result
    }
}

/// Control 0.1.70 introduced the SQv2 layout and the current tokenizer tool. Check the
/// feature itself so a newer compatible Control is accepted too.
fn current_control(root: &Path) -> bool {
    use std::io::Read;
    let mut family = String::new();
    root.join("setup.py").is_file()
        && root.join("tools/inkling_tokenizer.py").is_file()
        && root.join("serve/inkling_kind.py").is_file()
        && crate::platform::fs::open_regular_within(
            &root.join("strata_control/inkling_family.py"),
            256 * 1024,
        )
        .and_then(|file| file.take(256 * 1024).read_to_string(&mut family))
        .is_ok()
        && family.contains("Inkling-2-Mini-SQv2-20.strata")
}

fn verify_model(path: &Path, verified: Option<&str>, job: &JobHandle) -> Result<(), ProductError> {
    use std::io::Read;
    let (size, hash) = ink::pin(path).ok_or_else(|| refused(InklingError::UnsupportedFile))?;
    let file = crate::platform::fs::open_regular_within(path, u64::MAX)?;
    if file.metadata()?.len() != size {
        return Err(refused(InklingError::UnsupportedFile));
    }
    let digest = match verified {
        Some(verified) => verified.to_owned(),
        None => archive::digest_of(&file, || job.is_cancelled())?.ok_or(Cancelled)?,
    };
    if !digest.eq_ignore_ascii_case(hash) {
        return Err(refused(InklingError::UnsupportedFile));
    }
    if ink::main_pack(path) {
        use std::io::{Seek, SeekFrom};
        let mut file = file;
        file.seek(SeekFrom::Start(0))?;
        let mut header = [0; 8];
        file.read_exact(&mut header)?;
        if &header != b"STRATA\0\x01" {
            return Err(refused(InklingError::Header));
        }
    }
    Ok(())
}

pub(in crate::product::service) fn supports_download(
    file: &Path,
    expected: &str,
) -> Result<(), ProductError> {
    if ink::pin(file).is_some_and(|(_, digest)| digest.eq_ignore_ascii_case(expected)) {
        return Ok(());
    }
    Err(refused(InklingError::UnsupportedFile))
}

fn mark_row(draft: &ModelDraft, tokenizer: Option<&Path>) -> ModelDraft {
    let mut draft = draft.clone();
    if draft.fields.is_null() {
        draft.fields = json!({});
    }
    if let Some(fields) = draft.fields.as_object_mut() {
        let args = fields.entry("args").or_insert_with(|| json!([]));
        if let Some(args) = args.as_array_mut() {
            if !args.iter().any(|arg| arg.as_str() == Some(FLAG)) {
                args.push(json!(FLAG));
            }
            if let Some(folder) = tokenizer {
                args.extend([json!(ink::TOKENIZER), json!(folder)]);
            }
        }
    }
    draft
}

fn ready(directory: &Path) -> bool {
    ink::program(directory).is_file()
        && [
            "vocab.json",
            "token_type.json",
            "tokenizer.json",
            "merges.txt",
            "chat_template.jinja",
        ]
        .iter()
        .all(|name| directory.join("tokenizer").join(name).is_file())
}

fn fetch_tokenizer_inputs(payload: &Path, job: &JobHandle) -> Result<(), ProductError> {
    job.running(JobStage::Downloading, "Fetching the Inkling tokenizer");
    let raw = payload.join("tokenizer-source");
    std::fs::create_dir(&raw)?;
    for (file, size, sha) in TOKENIZER_FILES {
        let path = raw.join(file);
        let url = format!(
            "https://huggingface.co/strata-engine/Inkling-2-Mini-Strata/resolve/{TOKENIZER_COMMIT}/{file}"
        );
        fetch::get_file(&url, &path, &Terms::installer(size), job).map_err(ArchiveError::from)?;
        let actual = archive::digest_of(std::fs::File::open(&path)?, || job.is_cancelled())?
            .ok_or(Cancelled)?;
        if actual != sha {
            return Err(ArchiveError::ChecksumMismatch {
                expected: sha.into(),
                actual,
            }
            .into());
        }
    }
    Ok(())
}

fn tokenizer(
    payload: &Path,
    python: &Path,
    root: &Path,
    job: &JobHandle,
) -> Result<(), ProductError> {
    let raw = payload.join("tokenizer-source");
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    let args = [
        "-I".into(),
        "-B".into(),
        text(root.join("tools/inkling_tokenizer.py")),
        "--hf-json".into(),
        text(raw.join("tokenizer.json")),
        "--template".into(),
        text(raw.join("chat_template.jinja")),
        "--out".into(),
        text(payload.join("tokenizer")),
    ];
    job.running(JobStage::Preparing, "Preparing the Inkling tokenizer");
    ToolLog::open(job)?.run(python, &args, Duration::from_secs(120), job)?;
    if !ready(payload) {
        return Err(refused(InklingError::Incomplete(payload.to_owned())));
    }
    std::fs::remove_dir_all(raw)?;
    Ok(())
}

/// The four signed release assets of Strata 0.2.23 (the 0.1.71 engine revision).
fn plan(platform: ProductPlatform, variant: &str) -> Option<InstallPlan> {
    let (os, bytes, hash) = match (&platform, variant) {
        (ProductPlatform::Linux, "cuda12") => (
            "linux",
            663_455_746,
            "8b728c05677bd04169f5ff48a46b2938c15c7b76d8dba666ade3b18c52f9f2ba",
        ),
        (ProductPlatform::Linux, "cuda13") => (
            "linux",
            465_697_891,
            "c4c84c8db2b87f5c0728cf0a7e31668d2016e6eea597064557c8bc1739a2c59c",
        ),
        (ProductPlatform::Windows, "cuda12") => (
            "windows",
            636_148_879,
            "e29f37f3ce3ca2a38cbb6f19f988de63e30246961b1df46ca5211d444ab5605e",
        ),
        (ProductPlatform::Windows, "cuda13") => (
            "windows",
            444_288_933,
            "5acd1f226d7907b4a0775bf43ce7d17318a17d3812cdbe4d0e56369db6b8cdd5",
        ),
        _ => return None,
    };
    let file = format!("strata-inkling-0.1.71-{os}-x86_64-cuda-{variant}.tar.gz");
    let exe = if platform == ProductPlatform::Windows {
        "strata-inkling.exe"
    } else {
        "strata-inkling"
    };
    Some(InstallPlan {
        id: "strata-inkling".into(),
        backend: "strata".into(),
        label: "Strata Inkling".into(),
        version: "0.1.71".into(),
        platform,
        architecture: "x86_64".into(),
        known_download_bytes: Some(bytes),
        source: InstallSource::Archive {
            url: format!("https://github.com/Niko1221/Strata/releases/download/v0.2.23/{file}"),
            sha256: hash.into(),
            format: ArchiveFormat::TarGz,
            executable: exe.into(),
            required_files: vec!["engine-component.json".into(), "BUILD.json".into()],
            strip_components: 0,
        },
        validation_args: vec!["--version".into()],
        requirements: vec![],
        build: None,
        variant: Some(variant.into()),
    })
}

/// CUDA package family of the registered upstream Strata engine.
pub(super) fn component_variant(runtime: &RuntimeRegistration) -> Option<&'static str> {
    let mut sources = runtime.source.as_deref().unwrap_or_default().split(", ");
    let source = sources.find(|url| {
        url.starts_with("https://github.com/Niko1221/Strata/releases/download/")
            && url
                .rsplit('/')
                .next()
                .is_some_and(|name| name.starts_with("strata-engine-"))
    })?;
    ["cuda12", "cuda13"]
        .into_iter()
        .find(|v| source.ends_with(&format!("-cuda-{v}.tar.gz")))
}
