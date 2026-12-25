//! The runtime actions: adopting an existing installation, installing a verified one, rolling
//! back to the previous revision and removing a registration. The same `RemoveRuntime` is the way an
//! engine the catalog configures itself leaves the configuration (`remove_configured`); the refusal
//! that models run on the runtime is one rule for a managed, an adopted and a configured one alike
//! (`ProductService::models_on`), made over the **effective** catalog before any file is touched.
//!
//! An install stages the plan's archives in a folder of the product's `staging` directory and
//! downloads them into `paths.downloads`, the download cache below the data root that outlives the
//! job (`archive::cache`): a cancelled install leaves its bytes there, and the next install of the
//! same file continues them.
//!
//! An install goes under the plan's own id (`install_runtime`) or, when the client names the build
//! the person asked from, under the id of that managed registration (`update_runtime`): an engine
//! with several registrations is updated in the one that was chosen, and the models of that
//! registration keep running on it.
use super::actions::ActionResult;
use super::binding::Operation;
use super::reinstall::{replace_version_root, revisions_after_reinstall};
use super::runtime_ids::is_held_as_is;
use super::{
    CatalogBinding, InstallMarker, ProductService, cleanup_failure, forget_install_marker,
    job_slug, remove_backend_table, with_warnings,
};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use crate::backends::builds::{ProbeCtx, ProbeHost, SystemProbeHost};
use crate::backends::program::Hosting;
use crate::ident::{self, IdentKind};
use crate::platform::fs::canonical_path;
use crate::product::jobs::JobHandle;
use crate::product::storage_error::StorageError;
use crate::product::types::{
    InstallPlan, InstallSource, ProductPlatform, RuntimeOwnership, RuntimeRegistration,
    RuntimeRevision,
};
use crate::product::{ProductError, archive, device_check, storage};
use crate::sync::LockExt;
use serde_json::json;
use std::path::{Path, PathBuf};

impl ProductService {
    pub(super) fn adopt_runtime(
        &self,
        pin: &CatalogBinding,
        mut registration: RuntimeRegistration,
    ) -> ActionResult {
        let mut operation = self.begin(pin)?;
        if !registration.program.is_file() {
            return Err(ProductError::RuntimeProgramMissing {
                path: registration.program.clone(),
            });
        }
        registration.program = resolved_program(&registration.backend, &registration.program)?;
        if let Some(path) = &registration.runtime_dir {
            if !path.is_dir() {
                return Err(ProductError::RuntimeDirectoryMissing { path: path.clone() });
            }
            registration.runtime_dir = Some(canonical_path(path)?);
        }
        // The same program of the same engine registered under another name is that engine: a
        // second entry would list it twice, under names nobody can tell apart.
        if let Some(held) = self.same_program_elsewhere(&registration)? {
            return Ok((
                json!({"runtime": held.id}),
                "The engine is registered already; nothing was added".into(),
            ));
        }
        match self.registration_of(&registration.id)? {
            // the same registration asked for again: only its block is written (`is_held_as_is`)
            Some(held) if is_held_as_is(&held, &registration) => registration = held,
            Some(_) | None => {
                registration.ownership = RuntimeOwnership::Adopted;
                registration
                    .source
                    .get_or_insert_with(|| "user-selected existing installation".into());
            }
        }
        // An id that is an engine of the catalog's own is not written over; an id held for another
        // program is not taken from it.
        registration.id =
            self.free_runtime_id(&mut operation, &registration.id, &registration.version)?;
        self.refuse_taken_id(&registration)?;
        let candidate = self.write_runtime_block(&mut operation, &registration)?;
        // The registration first, so that the block the catalog gets is never, even for a moment, one
        // "from the configuration"; it is taken back when the catalog write is refused.
        let before = self.registration_of(&registration.id)?;
        self.upsert_registration(registration.clone())?;
        if let Err(error) = operation.save(&candidate) {
            return Err(self.restore_registration(&registration.id, before, error));
        }
        Ok((
            json!({"runtime": registration.id}),
            "Existing runtime adopted; files were left in place".into(),
        ))
    }

    /// The registration of another id for the engine and the program of `registration`.
    fn same_program_elsewhere(
        &self,
        registration: &RuntimeRegistration,
    ) -> Result<Option<RuntimeRegistration>, ProductError> {
        Ok(self.persisted_state()?.runtimes.into_iter().find(|held| {
            held.id != registration.id
                && held.backend == registration.backend
                && held.program == registration.program
        }))
    }

    pub(super) fn rollback_runtime(&self, pin: &CatalogBinding, id: &str) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let _state = self.lock_state();
        let mut state = self.persisted_state()?;
        let runtime = state
            .runtimes
            .iter_mut()
            .find(|runtime| runtime.id == id)
            .ok_or_else(|| ProductError::RuntimeNotRegistered { id: id.to_owned() })?;
        restore_previous_revision(runtime)?;
        let changed = runtime.clone();
        let candidate = self.write_runtime_block(&mut operation, &changed)?;
        operation.save(&candidate)?;
        storage::write_json_atomic(&self.inner.paths.state, &state)?;
        self.set_runtimes(state.runtimes);
        Ok((
            json!({"runtime": id, "version": changed.version}),
            "Previous runtime revision restored".into(),
        ))
    }

    pub(super) fn remove_runtime(
        &self,
        pin: &CatalogBinding,
        id: &str,
        delete_files: bool,
    ) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        // One rule for every kind of runtime, made before any file is touched: the rows of the
        // **effective** catalog (catalog, user catalog and machine overlay) that run on it.
        let models = self.models_on(pin, &text, id);
        if !models.is_empty() {
            return Err(ProductError::RuntimeInUse {
                id: id.to_owned(),
                models,
            });
        }
        let state_guard = self.lock_state();
        let mut state = self.persisted_state()?;
        let Some(runtime) = state
            .runtimes
            .iter()
            .find(|runtime| runtime.id == id)
            .cloned()
        else {
            // F13: the state file registers nothing, so this is an engine the catalog configures
            // itself: its `[backends.<id>]` block is the entry, and the entry is what goes. The
            // state file is not this removal's to write, so the lock is let go first; its files are
            // the owner's, so asking for them is refused here, beside the adopted one below.
            drop(state_guard);
            if delete_files {
                return Err(ProductError::ConfiguredFilesProtected { id: id.to_owned() });
            }
            return self.remove_configured(pin, &operation, &text, id);
        };
        if delete_files && runtime.ownership != RuntimeOwnership::Managed {
            return Err(ProductError::AdoptedFilesProtected);
        }
        state.runtimes.retain(|candidate| candidate.id != id);
        // A registration whose block is already gone is removed all the same.
        if let Some(candidate) = remove_backend_table(&text, id)? {
            operation.save(&candidate)?;
        }
        storage::write_json_atomic(&self.inner.paths.state, &state)?;
        self.set_runtimes(state.runtimes);
        // The state file is settled; deleting the files can take a while and needs no part of it.
        drop(state_guard);
        let warnings = if delete_files {
            remove_runtime_files(&self.inner.paths.runtimes, runtime)
        } else if runtime.ownership == RuntimeOwnership::Managed {
            forget_kept_install_markers(&runtime)
        } else {
            Vec::new()
        };
        Ok((
            json!({"runtime": id, "files_deleted": delete_files && warnings.is_empty()}),
            with_warnings("Runtime registration removed", &warnings),
        ))
    }

    /// Installs `plan` under its own id (a default id that is an engine of the catalog's own is not
    /// written over: the install gets `<id>-<version>` beside it).
    pub(super) fn install_runtime(
        &self,
        pin: &CatalogBinding,
        plan: &InstallPlan,
        job: &JobHandle,
    ) -> ActionResult {
        self.install_into(pin, plan, None, job)
    }

    /// Installs `plan` as the next version of the managed runtime `runtime`: the registration the
    /// person asked from, whatever id the plan names. See [`Self::plan_for`] for what is refused.
    pub(super) fn update_runtime(
        &self,
        pin: &CatalogBinding,
        plan: &InstallPlan,
        runtime: &str,
        job: &JobHandle,
    ) -> ActionResult {
        self.install_into(pin, plan, Some(runtime), job)
    }

    /// What `InstallRuntime` runs: [`Self::update_runtime`] for the registration the client names,
    /// [`Self::install_runtime`] when it names none.
    pub(super) fn install(
        &self,
        pin: &CatalogBinding,
        plan: &InstallPlan,
        runtime: Option<&str>,
        job: &JobHandle,
    ) -> ActionResult {
        let (result, message) = match runtime {
            Some(runtime) => self.update_runtime(pin, plan, runtime, job),
            None => self.install_runtime(pin, plan, job),
        }?;
        // The models that were there go on needing Strata's separate engines.
        let warnings = match result["runtime"].as_str() {
            Some(id) if plan.backend == "strata" => self.restore_components(pin, id, job),
            _ => Vec::new(),
        };
        Ok((result, with_warnings(&message, &warnings)))
    }

    fn install_into(
        &self,
        pin: &CatalogBinding,
        plan: &InstallPlan,
        runtime: Option<&str>,
        job: &JobHandle,
    ) -> ActionResult {
        let _installs = self.inner.install_lock.lock_recover();
        let asked = plan;
        let mut operation = self.begin(pin)?;
        let renamed = self.plan_for(&mut operation, runtime, asked)?;
        let plan = &renamed;
        validate_install_plan(plan)?;
        // A build runs what its plan names, so only the recipe's own plan for this PC is run.
        self.require_recipe_source(plan)?;
        if let Some(done) = self.return_to_kept_revision(&mut operation, plan)? {
            return Ok(done);
        }
        // The version the runtime runs, installed again, replaces its folder.
        let replaces = self.reinstall_of(pin, &operation.text()?, plan)?;
        let mut site = self.prepare_install_site(plan, job, replaces)?;
        // The download can take many minutes: a model is loaded and unloaded meanwhile.
        drop(operation);
        let ctx = self.probe_ctx();
        let probe = DeviceProbe {
            host: &SystemProbeHost,
            ctx: &ctx,
        };
        let fetch = self.inner.archive_fetch.as_ref();
        let downloads = &self.inner.paths.downloads;
        let payload = stage_install(plan, &site.stage, downloads, job, (&probe, fetch))?;
        let discard = |error: ProductError| error.with_cleanup(cleanup_failure(&site.stage));
        let mut operation = self.begin(pin).map_err(discard)?;
        let (plan, replaces) = self
            .plan_again(&mut operation, runtime, asked)
            .map_err(discard)?;
        let plan = &plan;
        site.version_root = self.version_root(plan);
        site.replaces = replaces;
        let mut warnings = publish_install(&site, &payload, job)?;
        let previous = if site.replaces {
            revisions_after_reinstall(self.registration_of(&plan.id)?.as_ref(), &site.version_root)
        } else {
            self.previous_revisions(&plan.id)?
        };
        let registration = managed_registration(plan, &site.version_root, previous);
        let candidate = self.write_runtime_block(&mut operation, &registration)?;
        let before = self.registration_of(&registration.id)?;
        self.upsert_registration(registration.clone())?;
        if let Err(error) = operation.save(&candidate) {
            let error = self.restore_registration(&registration.id, before, error);
            // A reinstall's folder is the one the restored registration names: it stays.
            if site.replaces {
                return Err(error);
            }
            let cleanup = cleanup_failure(&site.version_root);
            remove_empty_runtime_dir(&site.version_root);
            return Err(error.with_cleanup(cleanup));
        }
        // The runtime is registered: the directory is no longer an unfinished install.
        warnings.extend(forget_install_marker(&site.version_root));
        Ok((
            json!({"runtime": registration.id, "version": registration.version, "program": registration.program}),
            with_warnings(
                &format!("{} installed and checked; no model was loaded", plan.label),
                &warnings,
            ),
        ))
    }

    /// The plan and whether it replaces a folder, asked again once the files are staged: the catalog,
    /// the registrations and the model that runs can be others than when the install began.
    fn plan_again(
        &self,
        operation: &mut Operation<'_>,
        runtime: Option<&str>,
        plan: &InstallPlan,
    ) -> Result<(InstallPlan, bool), ProductError> {
        let plan = self.plan_for(operation, runtime, plan)?;
        let text = operation.text()?;
        let replaces = self.reinstall_of(operation.pin(), &text, &plan)?;
        if !replaces {
            self.clear_stale_version_root(&plan.id, &self.version_root(&plan))?;
        }
        Ok((plan, replaces))
    }

    pub(super) fn version_root(&self, plan: &InstallPlan) -> PathBuf {
        self.inner.paths.runtimes.join(&plan.id).join(plan.folder())
    }

    /// The plan as it is installed: under the id of the managed runtime `runtime` names, when the
    /// client names one, else under the id [`Self::plan_with_free_id`] gives it (a default id
    /// (`llama-cpp`) that is an engine of the catalog's own is not written over: the install gets
    /// `<id>-<version>` beside it).
    ///
    /// # Errors
    ///
    /// [`ProductError::RuntimeNotRegistered`] for an id no registration holds,
    /// [`ProductError::InstallTargetEngine`] for a registration of another engine than the plan's,
    /// and [`ProductError::RuntimeNotManaged`] for one this app did not install.
    fn plan_for(
        &self,
        operation: &mut Operation<'_>,
        runtime: Option<&str>,
        plan: &InstallPlan,
    ) -> Result<InstallPlan, ProductError> {
        let Some(id) = runtime else {
            return self.plan_with_free_id(operation, plan);
        };
        let held = self
            .registration_of(id)?
            .ok_or_else(|| ProductError::RuntimeNotRegistered { id: id.to_owned() })?;
        if held.backend != plan.backend {
            return Err(ProductError::InstallTargetEngine {
                id: held.id,
                actual: held.backend,
                requested: plan.backend.clone(),
            });
        }
        if held.ownership != RuntimeOwnership::Managed {
            return Err(ProductError::RuntimeNotManaged);
        }
        let mut targeted = plan.clone();
        targeted.id = held.id;
        Ok(targeted)
    }

    /// An install of a build the registration kept for a roll back (the person rolled back from it):
    /// the plan's folder is that revision's, made by this application from the same files, so the
    /// install returns to it as a roll back would, and nothing is downloaded. Without this, the
    /// "Update" after a roll back met its own kept folder and was refused (`VersionDirectoryInUse`).
    /// `None` when the plan's folder is no kept revision of the runtime.
    fn return_to_kept_revision(
        &self,
        operation: &mut Operation<'_>,
        plan: &InstallPlan,
    ) -> Result<Option<(serde_json::Value, String)>, ProductError> {
        let version_root = self.version_root(plan);
        let wanted = managed_registration(plan, &version_root, Vec::new());
        let _state = self.lock_state();
        let mut state = self.persisted_state()?;
        let Some(runtime) = state.runtimes.iter_mut().find(|held| held.id == plan.id) else {
            return Ok(None);
        };
        if !take_kept_revision(runtime, &wanted) {
            return Ok(None);
        }
        let changed = runtime.clone();
        let candidate = self.write_runtime_block(operation, &changed)?;
        operation.save(&candidate)?;
        storage::write_json_atomic(&self.inner.paths.state, &state)?;
        self.set_runtimes(state.runtimes);
        Ok(Some((
            json!({"runtime": changed.id, "version": changed.version, "program": changed.program}),
            format!(
                "{} was kept for a roll back and is in use again; nothing was downloaded",
                plan.label
            ),
        )))
    }

    /// Creates the directory an install of `plan` works in, an empty staging directory for this
    /// job, and clears the way for its runtime folder of the unfinished work of an earlier install.
    /// The runtime's own directory (`runtimes/<id>`) is not made here: `publish_install` makes it
    /// when there is a build to put in it, so an install that fails or is cancelled leaves none.
    fn prepare_install_site(
        &self,
        plan: &InstallPlan,
        job: &JobHandle,
        replaces: bool,
    ) -> Result<InstallSite, ProductError> {
        storage::ensure_private_layout(&self.inner.paths)?;
        let version_root = self.version_root(plan);
        if !replaces {
            self.clear_stale_version_root(&plan.id, &version_root)?;
        }
        let stage = self.inner.paths.staging.join(format!(
            "{}-{}-{}",
            plan.id,
            plan.version,
            job_slug(job.id())
        ));
        if stage.exists() {
            return Err(ProductError::StagingExists);
        }
        std::fs::create_dir(&stage).map_err(ProductError::CreateStagingDirectory)?;
        Ok(InstallSite {
            version_root,
            stage,
            replaces,
        })
    }

    /// The revisions kept for a rollback of runtime `id`: the ones it already has, and the
    /// registration this install replaces when that one is managed.
    fn previous_revisions(&self, id: &str) -> Result<Vec<RuntimeRevision>, ProductError> {
        let existing = self
            .persisted_state()?
            .runtimes
            .into_iter()
            .find(|runtime| runtime.id == id);
        Ok(revisions_after_install(existing.as_ref()))
    }
}

/// Where an install happens: the directory the runtime gets, and the staging directory its
/// files are first put into.
struct InstallSite {
    version_root: PathBuf,
    stage: PathBuf,
    /// The install is a reinstall: the staged build replaces the registered folder.
    replaces: bool,
}

/// The plan names a runtime this host can run, in names that are safe as directory names.
pub(super) fn validate_install_plan(plan: &InstallPlan) -> Result<(), ProductError> {
    ident::validate(
        IdentKind::Folder("runtime ID"),
        &plan.id,
        ident::MAX_KEY_BYTES,
    )?;
    ident::validate(
        IdentKind::VersionFolder("runtime version"),
        &plan.version,
        ident::MAX_KEY_BYTES,
    )?;
    // The build is a part of a folder name too: the folder of the install is checked whole.
    if let Some(variant) = &plan.variant {
        ident::validate(
            IdentKind::Folder("runtime build"),
            variant,
            ident::MAX_KEY_BYTES,
        )?;
    }
    ident::validate(
        IdentKind::VersionFolder("runtime folder"),
        &plan.folder(),
        ident::MAX_KEY_BYTES,
    )?;
    if plan.platform != ProductPlatform::current() || plan.architecture != std::env::consts::ARCH {
        return Err(ProductError::PlatformMismatch);
    }
    Ok(())
}

/// The path an adopted program is registered under, as an absolute path without `.` or `..` parts
/// and, on Windows, without the verbatim `\\?\` prefix (`canonical_path`): an engine handed a
/// verbatim path passes it on to tools that cannot read it (FreeToken's C compiler).
/// What the engine's adapter declares decides (`EngineAdapter::program`), not the file name: a native
/// program is resolved whole, links included, so that whatever looks beside it finds the build's own
/// files; the interpreter of a Python environment keeps its own name (`resolved_keeping_name`).
pub(super) fn resolved_program(backend: &str, program: &Path) -> Result<PathBuf, ProductError> {
    let in_environment = backend
        .parse::<BackendKind>()
        .is_ok_and(|kind| adapter(kind).program().hosting == Hosting::PythonEnvironment);
    if in_environment {
        resolved_keeping_name(program)
    } else {
        Ok(canonical_path(program)?)
    }
}

/// `program` with the links of the folders it is in resolved and **its own name kept**. The
/// interpreter of a Python environment is a link to the system's by design, and the interpreter finds
/// the environment from the path it was started by: resolving the file itself would register the
/// system interpreter and leave the environment.
fn resolved_keeping_name(program: &Path) -> Result<PathBuf, ProductError> {
    let (Some(parent), Some(name)) = (program.parent(), program.file_name()) else {
        return Ok(canonical_path(program)?);
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    Ok(canonical_path(parent)?.join(name))
}

/// The program, relative to the installed files, that the plan installs.
pub(super) fn install_executable(plan: &InstallPlan) -> &Path {
    match &plan.source {
        InstallSource::Archive { executable, .. }
        | InstallSource::Archives { executable, .. }
        | InstallSource::SourceBuild { executable, .. }
        | InstallSource::PythonEnvironment { executable, .. } => executable,
    }
}

/// Puts the plan's files in `stage` and proves the program is there; the install marker is
/// written, so the directory the files end up in is recognisably an unfinished install. Returns
/// the directory holding the files (`stage` itself, or a directory inside it). An archive is
/// downloaded into `downloads` — the cache below the data root that outlives this job — and only a
/// file whose digest matched is moved into `stage` for extraction.
fn stage_install(
    plan: &InstallPlan,
    stage: &Path,
    downloads: &Path,
    job: &JobHandle,
    (probe, fetch): (&DeviceProbe<'_>, Option<&archive::Fetch>),
) -> Result<PathBuf, ProductError> {
    let cache = archive::Cache::new(downloads.to_path_buf());
    let site = archive::Site::new(stage, &cache);
    let payload = match archive::install_with(plan, &site, job, fetch) {
        Ok(payload) => payload,
        Err(error) => {
            return Err(ProductError::from(error).with_cleanup(cleanup_failure(stage)));
        }
    };
    job.check_cancelled()?;
    let staged_program = payload.join(install_executable(plan));
    if !staged_program.is_file() {
        return Err(ProductError::StagedExecutableMissing {
            path: staged_program,
        }
        .with_cleanup(cleanup_failure(stage)));
    }
    if let Err(error) = InstallMarker::current().write(&payload) {
        return Err(ProductError::from(error).with_cleanup(cleanup_failure(stage)));
    }
    record_devices(plan, &payload, probe);
    Ok(payload)
}

/// How the staged build is asked which devices it can drive.
pub(super) struct DeviceProbe<'a> {
    pub(super) host: &'a dyn ProbeHost,
    pub(super) ctx: &'a ProbeCtx,
}

/// Asks the staged build of an engine that comes in builds (a plan that names its build, from an
/// archive) which devices it can drive, and keeps the answer in its folder. The install does not
/// depend on it: a build that runs on the processor here is installed all the same, and says so
/// afterwards (`engine_facts::compute`). Nothing is kept when nothing was asked or answered.
pub(super) fn record_devices(plan: &InstallPlan, payload: &Path, probe: &DeviceProbe<'_>) {
    let probeable = matches!(plan.source, InstallSource::Archive { .. })
        || (plan.backend == BackendKind::LlamaCpp.as_str()
            && matches!(plan.source, InstallSource::Archives { .. }));
    if plan.variant.is_none() || !probeable {
        return;
    }
    let program = payload.join(install_executable(plan));
    let Some(check) = device_check::probe(probe.host, probe.ctx, &program) else {
        return;
    };
    // best effort: a check that cannot be kept leaves the build unchecked, which the facts read as no statement
    let _ = device_check::write(payload, &check);
}

/// Moves the staged files to the directory the runtime keeps; what could not be cleaned up on
/// the way comes back as warnings.
fn publish_install(
    site: &InstallSite,
    payload: &Path,
    job: &JobHandle,
) -> Result<Vec<String>, ProductError> {
    let mut warnings = if site.replaces {
        replace_version_root(payload, &site.version_root, job, publish_payload)
    } else {
        publish_new(payload, &site.version_root, job).map(|()| Vec::new())
    }
    .map_err(|error| error.with_cleanup(cleanup_failure(&site.stage)))?;
    if payload != site.stage {
        warnings.extend(cleanup_failure(&site.stage).map(|failure| failure.to_string()));
    }
    Ok(warnings)
}

/// Publishes into a folder that is not there yet. The runtime's directory is made now and not at the
/// start of the install, and goes again when it is empty after a publish that failed or was cancelled:
/// a folder of another version is not empty and stays.
fn publish_new(payload: &Path, version_root: &Path, job: &JobHandle) -> Result<(), ProductError> {
    let Some(runtime_root) = version_root.parent() else {
        return publish_payload(payload, version_root, job);
    };
    std::fs::create_dir_all(runtime_root).map_err(ProductError::CreateRuntimeDirectory)?;
    let published = publish_payload(payload, version_root, job);
    if published.is_err() {
        remove_empty_runtime_dir(version_root);
    }
    published
}

/// Removes the directory `version_root` is in when nothing is left in it.
fn remove_empty_runtime_dir(version_root: &Path) {
    if let Some(runtime_root) = version_root.parent() {
        // best effort: `remove_dir` takes only an empty folder, and a leftover empty one is harmless
        let _ = std::fs::remove_dir(runtime_root);
    }
}

#[cfg(not(windows))]
fn publish_payload(source: &Path, target: &Path, job: &JobHandle) -> Result<(), ProductError> {
    job.check_cancelled()?;
    std::fs::rename(source, target).map_err(ProductError::Publish)
}

/// Windows can briefly refuse to move a tree containing binaries that just ran a check.
/// Keep the publish atomic and retry only access and sharing errors, for at most ten seconds.
#[cfg(windows)]
fn publish_payload(source: &Path, target: &Path, job: &JobHandle) -> Result<(), ProductError> {
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
    };

    for delay in [50, 100, 200, 400, 800, 1600, 2400, 4000] {
        job.check_cancelled()?;
        match std::fs::rename(source, target) {
            Ok(()) => return Ok(()),
            Err(error)
                if !matches!(
                    error
                        .raw_os_error()
                        .and_then(|code| u32::try_from(code).ok()),
                    Some(ERROR_ACCESS_DENIED | ERROR_LOCK_VIOLATION | ERROR_SHARING_VIOLATION)
                ) =>
            {
                return Err(ProductError::Publish(error));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(delay)),
        }
    }
    job.check_cancelled()?;
    std::fs::rename(source, target).map_err(ProductError::Publish)
}

/// The registration of a runtime this application installed into `version_root`.
pub(super) fn managed_registration(
    plan: &InstallPlan,
    version_root: &Path,
    previous: Vec<RuntimeRevision>,
) -> RuntimeRegistration {
    let (source, integrity) = match &plan.source {
        InstallSource::Archive { url, sha256, .. } => {
            (Some(url.clone()), Some(format!("sha256:{sha256}")))
        }
        InstallSource::Archives { parts, .. } | InstallSource::SourceBuild { parts, .. } => (
            Some(
                parts
                    .iter()
                    .map(|part| part.url.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Some(
                parts
                    .iter()
                    .map(|part| format!("sha256:{}", part.sha256))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ),
        InstallSource::PythonEnvironment { packages, lock, .. } => (
            Some(format!("PyPI: {}", packages.join(", "))),
            Some(format!("lock:sha256:{}", lock.sha256)),
        ),
    };
    RuntimeRegistration {
        id: plan.id.clone(),
        backend: plan.backend.clone(),
        label: plan.label.clone(),
        version: plan.version.clone(),
        // Recipes write `/`; collecting the components records the platform's own separator.
        program: version_root
            .join(install_executable(plan))
            .components()
            .collect(),
        runtime_dir: Some(version_root.to_path_buf()),
        ownership: RuntimeOwnership::Managed,
        source,
        integrity,
        previous,
    }
}

/// The revisions a new install of a runtime keeps for a rollback: those `existing` already
/// had, then `existing` itself when this application installed it. An adopted installation is
/// not ours to roll back to.
pub(super) fn revisions_after_install(
    existing: Option<&RuntimeRegistration>,
) -> Vec<RuntimeRevision> {
    let mut previous = existing.map_or_else(Vec::new, |runtime| runtime.previous.clone());
    if let Some(old) = existing
        && old.ownership == RuntimeOwnership::Managed
    {
        previous.push(revision_of(old));
    }
    previous
}

/// The files and source `runtime` is registered with now, as a revision to return to.
fn revision_of(runtime: &RuntimeRegistration) -> RuntimeRevision {
    RuntimeRevision {
        version: runtime.version.clone(),
        program: runtime.program.clone(),
        runtime_dir: runtime.runtime_dir.clone(),
        source: runtime.source.clone(),
        integrity: runtime.integrity.clone(),
        label: Some(runtime.label.clone()),
    }
}

/// Makes the newest previous revision of a managed `runtime` the current one, and the current
/// one the newest previous revision, so a second rollback undoes the first.
pub(super) fn restore_previous_revision(
    runtime: &mut RuntimeRegistration,
) -> Result<(), ProductError> {
    if runtime.ownership != RuntimeOwnership::Managed {
        return Err(ProductError::RuntimeNotManaged);
    }
    let previous = runtime
        .previous
        .pop()
        .ok_or_else(|| ProductError::NoPreviousRevision {
            id: runtime.id.clone(),
        })?;
    if !previous.program.is_file() {
        return Err(ProductError::PreviousProgramMissing {
            path: previous.program,
        });
    }
    runtime.previous.push(revision_of(runtime));
    if let Some(label) = previous.label {
        runtime.label = label;
    }
    runtime.version = previous.version;
    runtime.program = previous.program;
    runtime.runtime_dir = previous.runtime_dir;
    runtime.source = previous.source;
    runtime.integrity = previous.integrity;
    Ok(())
}

/// Makes the revision of a managed `runtime` that is `wanted` (same folder, program, version and
/// digests) the current one, and the current one the newest previous revision. `false`, and
/// `runtime` untouched, when no kept revision is `wanted` or its program is gone.
pub(super) fn take_kept_revision(
    runtime: &mut RuntimeRegistration,
    wanted: &RuntimeRegistration,
) -> bool {
    if runtime.ownership != RuntimeOwnership::Managed {
        return false;
    }
    let Some(at) = runtime.previous.iter().position(|kept| {
        kept.runtime_dir == wanted.runtime_dir
            && kept.program == wanted.program
            && kept.version == wanted.version
            && kept.integrity == wanted.integrity
            && kept.program.is_file()
    }) else {
        return false;
    };
    let kept = runtime.previous.remove(at);
    runtime.previous.push(revision_of(runtime));
    runtime.label.clone_from(&wanted.label);
    runtime.version = kept.version;
    runtime.program = kept.program;
    runtime.runtime_dir = kept.runtime_dir;
    runtime.source = kept.source;
    runtime.integrity = kept.integrity;
    true
}

/// The files stay. A marker that outlived the registration would let a later install of the
/// same version take the kept directory for an unfinished install of its own and replace it.
/// A marker that cannot be removed is returned as text for the job's result.
pub(super) fn forget_kept_install_markers(runtime: &RuntimeRegistration) -> Vec<String> {
    let previous = runtime
        .previous
        .iter()
        .filter_map(|row| row.runtime_dir.as_ref());
    runtime
        .runtime_dir
        .iter()
        .chain(previous)
        .filter_map(|directory| forget_install_marker(directory))
        .collect()
}

/// Deletes the files of a managed `runtime` under `root`, the current version and, since the
/// registration is already gone, the superseded ones kept for a rollback. A version that stays
/// (Windows deletes no file a program holds open) is reported, and is marked as the unfinished work
/// of this process, so that installing the same version again clears it instead of refusing.
pub(super) fn remove_runtime_files(root: &Path, runtime: RuntimeRegistration) -> Vec<String> {
    let previous = runtime.previous.into_iter().map(|row| row.runtime_dir);
    let mut warnings = Vec::new();
    for directory in std::iter::once(runtime.runtime_dir)
        .chain(previous)
        .flatten()
    {
        let Err(error) = storage::remove_managed_tree(root, &directory) else {
            continue;
        };
        warnings.push(error.to_string());
        if !matches!(error, StorageError::Remove { .. }) || !directory.is_dir() {
            continue;
        }
        if let Err(error) = InstallMarker::current().write(&directory) {
            warnings.push(error.to_string());
        }
    }
    warnings
}

#[cfg(all(test, windows))]
mod publish_retry_tests;

#[cfg(test)]
mod runtime_dir_tests;

#[cfg(test)]
mod version_folder_tests {
    use super::*;
    use crate::product::ArchiveFormat;

    #[test]
    fn a_pep440_local_version_reaches_installation_but_unsafe_components_do_not() {
        let mut plan = InstallPlan {
            id: "freetoken".into(),
            backend: "freetoken".into(),
            label: "synthetic".into(),
            version: "0.2.2+g9866a699f".into(),
            platform: ProductPlatform::current(),
            architecture: std::env::consts::ARCH.into(),
            source: InstallSource::Archive {
                url: "https://downloads.example.org/runtime.zip".into(),
                sha256: "0".repeat(64),
                format: ArchiveFormat::Zip,
                executable: "python.exe".into(),
                required_files: Vec::new(),
                strip_components: 0,
            },
            validation_args: vec!["--version".into()],
            known_download_bytes: None,
            requirements: Vec::new(),
            build: None,
            variant: None,
        };
        validate_install_plan(&plan).unwrap();
        plan.variant = Some("cuda13".into());
        validate_install_plan(&plan).unwrap();
        plan.version = "../0.2.2+cuda13".into();
        assert!(validate_install_plan(&plan).is_err());
        plan.version = "0.2.2+cuda13".into();
        plan.id = "unsafe+id".into();
        assert!(validate_install_plan(&plan).is_err());
    }
}
