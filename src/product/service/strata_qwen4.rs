//! Install the Qwen4 shape engine, its converted tokenizer and the tier's conversion for that
//! engine together on first use.

use super::ProductService;
use super::strata_qwen4_main::{Conversion, convert};
use crate::backends::strata_qwen4 as qwen;
use crate::control_error::Cause;
use crate::product::archive::{self, ToolLog};
use crate::product::jobs::JobHandle;
use crate::product::types::{
    ArchiveFormat, InstallPlan, InstallSource, JobStage, ProductPlatform, RuntimeOwnership,
    RuntimeRegistration,
};
use crate::product::{Cancelled, ProductError};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
enum QwenError {
    #[error(
        "Install or update the managed Strata runtime to add a Qwen4 native pack. An adopted runtime needs the q4-lite-0.1.84 component and its converted tokenizer."
    )]
    Runtime,
    #[error("The Qwen4 component at {} is incomplete. Repair the managed Strata runtime.", .0.display())]
    Incomplete(PathBuf),
    #[error("Qwen4 requires the released {} file; check its length and SHA-256.", .0.display())]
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
        let registration = self.qwen4_component(runtime, job)?;
        let root = registration
            .runtime_dir
            .as_deref()
            .ok_or_else(|| failed(QwenError::Runtime))?;
        let component = root.join(qwen::DIRECTORY);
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
        let component = what.root.join(qwen::DIRECTORY);
        let _guard = self.lock_operations();
        self.check_qwen4_runtime(registration)?;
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

    pub(super) fn qwen4_component(
        &self,
        runtime: &str,
        job: &JobHandle,
    ) -> Result<crate::product::types::RuntimeRegistration, ProductError> {
        let rt = self
            .registration_of(runtime)?
            .ok_or_else(|| failed(QwenError::Runtime))?;
        let root = rt
            .runtime_dir
            .as_deref()
            .filter(|root| {
                rt.backend == "strata" && root.join("strata_control/qwen4_family.py").is_file()
            })
            .ok_or_else(|| failed(QwenError::Runtime))?;
        let dest = root.join(qwen::DIRECTORY);
        if qwen::program(&dest).is_file() {
            return Ok(rt);
        }
        if dest.exists() {
            return Err(failed(QwenError::Incomplete(dest)));
        }
        if rt.ownership != RuntimeOwnership::Managed
            || !root.starts_with(&self.inner.paths.runtimes)
        {
            return Err(failed(QwenError::Runtime));
        }
        let variant = super::strata_inkling::component_variant(&rt)
            .ok_or_else(|| failed(QwenError::Runtime))?;
        let plan =
            plan(ProductPlatform::current(), variant).ok_or_else(|| failed(QwenError::Runtime))?;
        let stage = self.inner.paths.staging.join(format!("qwen4-{}", job.id()));
        let cache = archive::Cache::new(self.inner.paths.downloads.clone());
        let result = (|| {
            let payload = archive::install_with(
                &plan,
                &archive::Site::new(&stage, &cache),
                job,
                self.inner.archive_fetch.as_ref(),
            )?;
            let _guard = self.lock_operations();
            self.check_qwen4_runtime(&rt)?;
            if !qwen::program(&dest).is_file() {
                job.check_cancelled()?;
                std::fs::rename(payload, &dest)?;
            }
            Ok(rt)
        })();
        // best effort: a cancelled transfer or racing install keeps its original outcome.
        let _ = std::fs::remove_dir_all(&stage);
        result
    }

    pub(super) fn check_qwen4_runtime(
        &self,
        rt: &crate::product::types::RuntimeRegistration,
    ) -> Result<(), ProductError> {
        let current = self
            .registration_of(&rt.id)?
            .ok_or_else(|| failed(QwenError::Runtime))?;
        if current.runtime_dir != rt.runtime_dir || current.source != rt.source {
            return Err(failed(QwenError::Runtime));
        }
        Ok(())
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

/// An own-file add has no Hub manifest. Check both the official pack and its selected lookup table.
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
        let (size, hash) =
            qwen::local_pin(&path).ok_or_else(|| failed(QwenError::File(path.clone())))?;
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

fn plan(platform: ProductPlatform, variant: &str) -> Option<InstallPlan> {
    let (os, bytes, sha256) = match (&platform, variant) {
        (ProductPlatform::Linux, "cuda12") => (
            "linux",
            875_716_206,
            "2721617be69dc37159d8b0f6603126d2e87aea475c5521e9f6cdb6787a589e16",
        ),
        (ProductPlatform::Linux, "cuda13") => (
            "linux",
            562_491_703,
            "3af144ef6d58f1a8a57a7f4a4a6f600716858158715700a61e32e7ddbf293163",
        ),
        (ProductPlatform::Windows, "cuda12") => (
            "windows",
            807_132_095,
            "631f1f608f57cdbea499b60b0834585b893b69b6308ff5ac1a97f42b17783d4f",
        ),
        (ProductPlatform::Windows, "cuda13") => (
            "windows",
            539_093_894,
            "6c7802119c9f179e1c1a39e6c15e55c02df3763a0066ac831d59217e5281b795",
        ),
        _ => return None,
    };
    let file = format!("strata-q4-lite-0.1.84-{os}-x86_64-cuda-{variant}.tar.gz");
    // The engine the package holds, which is the file the launcher runs (`qwen::program`).
    let exe = if platform == ProductPlatform::Windows {
        format!("{}.exe", qwen::ENGINE)
    } else {
        qwen::ENGINE.to_owned()
    };
    Some(InstallPlan {
        id: "strata-q4-lite".into(),
        backend: "strata".into(),
        label: "Strata Qwen4".into(),
        version: "0.1.84".into(),
        platform,
        architecture: "x86_64".into(),
        known_download_bytes: Some(bytes),
        source: InstallSource::Archive {
            url: format!("https://github.com/Niko1221/Strata/releases/download/v0.2.34/{file}"),
            sha256: sha256.into(),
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

#[cfg(test)]
mod tests {
    use super::plan;
    use crate::backends::strata_qwen4 as qwen;
    use crate::product::types::{InstallPlan, InstallSource, ProductPlatform};
    use std::path::{Path, PathBuf};

    /// The executable a plan names; the component is one archive.
    fn executable_of(plan: Option<InstallPlan>) -> PathBuf {
        match plan.expect("a pinned variant").source {
            InstallSource::Archive { executable, .. } => executable,
            _ => panic!("the component is one archive"),
        }
    }

    /// A plan that names an executable the archive does not hold fails every install with
    /// `MissingExecutable`: the removed `strata-q4-lite` engine did, on both platforms.
    #[test]
    fn every_pinned_variant_installs_the_engine_the_package_holds() {
        for (platform, variant, name) in [
            (ProductPlatform::Linux, "cuda12", "strata"),
            (ProductPlatform::Linux, "cuda13", "strata"),
            (ProductPlatform::Windows, "cuda12", "strata.exe"),
            (ProductPlatform::Windows, "cuda13", "strata.exe"),
        ] {
            assert_eq!(
                executable_of(plan(platform, variant)),
                PathBuf::from(name),
                "{variant}"
            );
        }
    }

    /// The plan and the launcher name the same file on the platform this test runs on.
    #[test]
    fn the_plan_installs_the_engine_the_launcher_runs() {
        let executable = executable_of(plan(ProductPlatform::current(), "cuda13"));
        assert_eq!(executable, qwen::program(Path::new("")));
    }
}
