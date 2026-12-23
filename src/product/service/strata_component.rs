//! The shape engines of Strata that Qwen4 and Muse run on: separate archives of the same releases,
//! each unpacked into its own folder of the managed runtime. One is fetched when the first model
//! that needs it is added, and again after an install of Strata, whose new folder holds none of
//! them while the models already in the catalog go on needing them ([`restore_components`]).
//! Inkling has its own installer (`strata_inkling`), because its tokenizer comes with it.
//!
//! [`restore_components`]: ProductService::restore_components

use super::strata_inkling::component_variant;
use super::{CatalogBinding, ProductService};
use crate::backend_kind::BackendKind;
use crate::backends::{strata_glimmer as glimmer, strata_inkling as inkling, strata_qwen4 as qwen};
use crate::config::ModelConfig;
use crate::control_error::Cause;
use crate::product::ProductError;
use crate::product::archive;
use crate::product::jobs::JobHandle;
use crate::product::storage;
use crate::product::types::{
    ArchiveFormat, InstallPlan, InstallSource, ProductPlatform, RuntimeOwnership,
    RuntimeRegistration,
};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
enum ComponentError {
    #[error(
        "This model needs Strata's {model} engine, which the installed Strata does not have. Update Strata on the engines page, then try again."
    )]
    Runtime { model: &'static str },
    #[error("Strata's {model} engine at {} is incomplete. Reinstall Strata.", .folder.display())]
    Incomplete {
        model: &'static str,
        folder: PathBuf,
    },
}

/// One pinned archive: the system, the CUDA build, its bytes and its SHA-256.
type Pin = (ProductPlatform, &'static str, u64, &'static str);

/// A shape engine as this module installs it.
pub(super) struct Shape {
    /// The models it runs, as the messages name them.
    model: &'static str,
    /// The archive's name (`strata-<archive>-<version>-…`).
    archive: &'static str,
    version: &'static str,
    tag: &'static str,
    pins: [Pin; 4],
    /// The folder of the pinned version, and the program inside it.
    directory: &'static str,
    engine: &'static str,
    program: fn(&Path) -> PathBuf,
    /// The folder a start from a runtime folder runs.
    component: fn(&Path) -> PathBuf,
    /// The file of the runtime's Control that knows the model.
    control: &'static str,
}

pub(super) const QWEN4: Shape = Shape {
    model: "Qwen4",
    archive: "q4-lite",
    version: "0.1.89",
    tag: "v0.2.37",
    pins: [
        (
            ProductPlatform::Linux,
            "cuda12",
            925_376_688,
            "9c149d303920f76c4f6bb6a982fd46787a8953e51d5d6ed1d6692a8e5af4b1b4",
        ),
        (
            ProductPlatform::Linux,
            "cuda13",
            585_684_602,
            "f047c8529385eecd36a1b8707513f7ca0d3df1b1d94407f9f09bbeb07f1f8c0e",
        ),
        (
            ProductPlatform::Windows,
            "cuda12",
            896_489_930,
            "e07c38a34eb8f332608ed5ef24ba06558d92ac091b3b9e9de17bf192807a246a",
        ),
        (
            ProductPlatform::Windows,
            "cuda13",
            561_983_608,
            "2999584688b54ecb7e81c8f01ee14d7dff57bb29b8242387721cb6ae6c0976cf",
        ),
    ],
    directory: qwen::DIRECTORY,
    engine: qwen::ENGINE,
    program: qwen::program,
    component: qwen::component,
    control: "strata_control/qwen4_family.py",
};

pub(super) const MUSE: Shape = Shape {
    model: "Muse Glimmer",
    archive: "glimmer",
    version: "0.1.91",
    tag: "v0.2.39",
    pins: [
        (
            ProductPlatform::Linux,
            "cuda12",
            824_110_493,
            "66bf20e4a4938fd802382ecb28f56ddbfd5ae7a0139b21eb8cd51efda1bc87a7",
        ),
        (
            ProductPlatform::Linux,
            "cuda13",
            576_874_689,
            "5ef75ca11d6f90d099f4cc484715c41dfce8b8d451cf0ce9556dbdc5bbbcbb59",
        ),
        (
            ProductPlatform::Windows,
            "cuda12",
            818_674_235,
            "464f9354496905b21c776797e74f3d84495997a0fb82fa4f29278fc2d0a58498",
        ),
        (
            ProductPlatform::Windows,
            "cuda13",
            555_840_761,
            "0efeac0b4a1f8eee80378658b9c3153caa63fdeb00c5d00c53e995da83a1f2e6",
        ),
    ],
    directory: glimmer::DIRECTORY,
    engine: glimmer::ENGINE,
    program: glimmer::program,
    component: glimmer::component,
    control: "strata_control/glimmer_family.py",
};

impl Shape {
    fn refused(&self) -> ProductError {
        ProductError::Prepare(Cause::new(ComponentError::Runtime { model: self.model }))
    }

    fn plan(&self, platform: ProductPlatform, variant: &str) -> Option<InstallPlan> {
        let (_, _, bytes, sha256) = self
            .pins
            .iter()
            .find(|(system, build, ..)| *system == platform && *build == variant)?;
        let (os, suffix) = match platform {
            ProductPlatform::Windows => ("windows", ".exe"),
            _ => ("linux", ""),
        };
        let file = format!(
            "strata-{}-{}-{os}-x86_64-cuda-{variant}.tar.gz",
            self.archive, self.version
        );
        Some(InstallPlan {
            id: format!("strata-{}", self.archive),
            backend: "strata".into(),
            label: format!("Strata {}", self.model),
            version: self.version.into(),
            platform,
            architecture: "x86_64".into(),
            known_download_bytes: Some(*bytes),
            source: InstallSource::Archive {
                url: format!(
                    "https://github.com/Niko1221/Strata/releases/download/{}/{file}",
                    self.tag
                ),
                sha256: (*sha256).into(),
                format: ArchiveFormat::TarGz,
                executable: format!("{}{suffix}", self.engine).into(),
                required_files: vec!["engine-component.json".into(), "BUILD.json".into()],
                strip_components: 0,
            },
            validation_args: vec!["--version".into()],
            requirements: vec![],
            build: None,
            variant: Some(variant.into()),
        })
    }
}

impl ProductService {
    /// Whether the runtime `rt` has the engine `shape`, or can be given it: `None` when it is
    /// there, else the plan that installs it. Nothing is fetched or written.
    pub(super) fn component_plan(
        &self,
        rt: &RuntimeRegistration,
        shape: &Shape,
    ) -> Result<Option<InstallPlan>, ProductError> {
        let root = rt
            .runtime_dir
            .as_deref()
            .filter(|root| rt.backend == "strata" && root.join(shape.control).is_file())
            .ok_or_else(|| shape.refused())?;
        if (shape.program)(&(shape.component)(root)).is_file() {
            return Ok(None);
        }
        let folder = root.join(shape.directory);
        if folder.exists() {
            return Err(ProductError::Prepare(Cause::new(
                ComponentError::Incomplete {
                    model: shape.model,
                    folder,
                },
            )));
        }
        let managed = rt.ownership == RuntimeOwnership::Managed
            && root.starts_with(&self.inner.paths.runtimes);
        managed
            .then(|| component_variant(rt))
            .flatten()
            .and_then(|variant| shape.plan(ProductPlatform::current(), variant))
            .map(Some)
            .ok_or_else(|| shape.refused())
    }

    /// The runtime `runtime` with the engine `shape` in it, installed now when it is not there.
    pub(super) fn with_component(
        &self,
        runtime: &str,
        shape: &Shape,
        job: &JobHandle,
    ) -> Result<(RuntimeRegistration, PathBuf), ProductError> {
        let rt = self
            .registration_of(runtime)?
            .ok_or_else(|| shape.refused())?;
        let plan = self.component_plan(&rt, shape)?;
        let root = rt.runtime_dir.clone().ok_or_else(|| shape.refused())?;
        let Some(plan) = plan else {
            return Ok((rt, (shape.component)(&root)));
        };
        let dest = root.join(shape.directory);
        let stage = (self.inner.paths.staging).join(format!("{}-{}", shape.archive, job.id()));
        let result = self.install_component(&plan, (&stage, &dest), &rt, job);
        // best effort: a cancelled transfer or racing install keeps its original outcome.
        let _ = std::fs::remove_dir_all(&stage);
        result.map(|()| (rt, dest))
    }

    fn install_component(
        &self,
        plan: &InstallPlan,
        (stage, dest): (&Path, &Path),
        rt: &RuntimeRegistration,
        job: &JobHandle,
    ) -> Result<(), ProductError> {
        let cache = archive::Cache::new(self.inner.paths.downloads.clone());
        let payload = archive::install_with(
            plan,
            &archive::Site::new(stage, &cache),
            job,
            self.inner.archive_fetch.as_ref(),
        )?;
        let _guard = self.lock_operations();
        self.check_strata_runtime(rt)?;
        if !dest.exists() {
            job.check_cancelled()?;
            std::fs::rename(payload, dest)?;
        }
        Ok(())
    }

    /// Refuses when the runtime `rt` was replaced since it was read.
    pub(super) fn check_strata_runtime(
        &self,
        rt: &RuntimeRegistration,
    ) -> Result<(), ProductError> {
        let current = self.registration_of(&rt.id)?;
        if current.is_some_and(|now| now.runtime_dir == rt.runtime_dir && now.source == rt.source) {
            return Ok(());
        }
        Err(ProductError::RuntimeNotRegistered { id: rt.id.clone() })
    }

    /// Fetches the shape engines the catalog's models need into the Strata runtime `id` that was
    /// just installed, and answers a warning for each that could not be: Strata itself is in place
    /// then, and adding or preparing such a model again fetches its engine.
    pub(super) fn restore_components(
        &self,
        pin: &CatalogBinding,
        id: &str,
        job: &JobHandle,
    ) -> Vec<String> {
        let models = match self.strata_models(pin, id) {
            Ok(models) => models,
            Err(error) => return vec![error.to_string()],
        };
        let model_dir = &self.inner.paths.models;
        let qwen4 = models.iter().any(|model| {
            qwen::gguf_row(&model.args) || qwen::local_pack(&model_dir.join(&model.file))
        });
        let muse = models.iter().any(|model| glimmer::row(&model.args));
        let mut warnings: Vec<String> = [(qwen4, &QWEN4), (muse, &MUSE)]
            .into_iter()
            .filter(|(needed, _)| *needed)
            .filter_map(|(_, shape)| self.with_component(id, shape, job).err())
            .map(|error| error.to_string())
            .collect();
        if models.iter().any(|model| inkling::row(&model.args)) {
            warnings.extend(self.inkling_component(id, job).err().map(|e| e.to_string()));
        }
        warnings
    }

    /// The models of the pinned catalog that run on the Strata runtime `id`.
    fn strata_models(
        &self,
        pin: &CatalogBinding,
        id: &str,
    ) -> Result<Vec<ModelConfig>, ProductError> {
        let text = storage::read_or_empty(&pin.catalog)?;
        let config = pin
            .load_as_daemon(&text)
            .map_err(|error| ProductError::Validator(Cause::new(error)))?;
        Ok(config
            .models
            .into_iter()
            .filter(|model| {
                model.backend_kind() == BackendKind::Strata && model.backend_runtime == id
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{MUSE, QWEN4, Shape};
    use crate::product::types::{InstallSource, ProductPlatform};
    use std::path::{Path, PathBuf};

    fn executable(shape: &Shape, platform: ProductPlatform, variant: &str) -> PathBuf {
        match shape
            .plan(platform, variant)
            .expect("a pinned build")
            .source
        {
            InstallSource::Archive { executable, .. } => executable,
            _ => panic!("the component is one archive"),
        }
    }

    /// A plan that names an executable the archive does not hold fails every install with
    /// `MissingExecutable`: the removed `strata-q4-lite` engine did, on both platforms.
    #[test]
    fn every_pinned_build_installs_the_engine_its_package_holds() {
        for variant in ["cuda12", "cuda13"] {
            for (shape, name) in [(&QWEN4, "strata"), (&MUSE, "strata-glimmer")] {
                assert_eq!(
                    executable(shape, ProductPlatform::Linux, variant),
                    PathBuf::from(name)
                );
                assert_eq!(
                    executable(shape, ProductPlatform::Windows, variant),
                    PathBuf::from(format!("{name}.exe"))
                );
            }
        }
    }

    /// The plan, the folder and the launcher agree on the version and on the program.
    #[test]
    fn the_plan_installs_what_the_launcher_runs() {
        for shape in [&QWEN4, &MUSE] {
            assert_eq!(
                executable(shape, ProductPlatform::current(), "cuda13"),
                (shape.program)(Path::new(""))
            );
            assert_eq!(
                shape.directory,
                format!("{}-{}", shape.archive, shape.version)
            );
        }
    }
}
