//! What each [`ProductAction`] does once `dispatch` has made it a job: one method per action,
//! with `run_pinned` choosing among them. The runtime and the supervisor actions are in
//! `runtime_actions` and `control_actions`, the two role actions delegate to `roles`, which writes
//! the user catalog and not the product's catalog file, and the two Hugging Face actions delegate
//! to `hf`, which writes a verified weights file into the models folder and, only for a download
//! that carries the row to add (`DownloadModel::add`), the model's row in the catalog.
//!
//! An action that changes a catalog begins an `Operation` on the binding it is pinned to
//! (`binding`): it reads the text it edits through the operation and writes through it, so one
//! change reads and writes one file, and a service that moved meanwhile refuses the write.
use self::Registration::Ordinary;
use super::autostart::set_autostart;
use super::diagnostics::export_action;
use super::hf::discard::discard_download;
use super::hf::download::{Request, download_model};
use super::hf::search::search_models;
use super::orphan_roles;
use super::remove_files::OwnedFiles;
use super::roles::set_role;
use super::vision::Reach;
use super::{CatalogBinding, ProductService, write_export};
use crate::backend_kind::BackendKind;
use crate::platform::fs::Mode;
use crate::product::jobs::JobHandle;
use crate::product::registered_name::with_library_name;
use crate::product::registered_quant::with_file_quant;
use crate::product::registered_reasoning::with_file_defaults;
use crate::product::setup_fault::setup_fault;
use crate::product::types::ProductAction::{
    InstallRuntime, Preflight, RegisterBackendModel, RegisterModel,
};
use crate::product::types::{ModelDraft, ProductAction};
use crate::product::{Cause, ProductError, catalog, recipes, storage};
use crate::sync::LockExt;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// What an action reports: the value a client reads and the line the job ends with.
pub(super) type ActionResult = Result<(Value, String), ProductError>;

impl ProductService {
    /// [`ProductService::run_pinned`] for the binding the service has now.
    #[cfg(test)]
    pub(super) fn run_action(&self, action: ProductAction, job: &JobHandle) -> ActionResult {
        self.run_pinned(action, job, &self.binding())
    }

    /// One action, run to its end for a change made on `pin`.
    pub(super) fn run_pinned(
        &self,
        action: ProductAction,
        job: &JobHandle,
        pin: &CatalogBinding,
    ) -> ActionResult {
        match action {
            ProductAction::Refresh => self.refresh(),
            ProductAction::FindInstallPlan { backend, variant } => {
                self.find_install_plan(&backend, variant.as_deref())
            }
            ProductAction::SearchModels { query } => search_models(self, &query, job),
            ProductAction::DownloadModel {
                repo,
                file,
                expected_sha256,
                add,
            } => {
                let request = Request::new(repo, file, expected_sha256, add);
                download_model(self, pin, &request, job)
            }
            action @ ProductAction::DiscardDownload { .. } => discard_download(self, &action),
            ProductAction::PrepareModel { pair, runtime } => self.prepare(&pair, &runtime, job),
            ProductAction::FetchPrepareNeeds { pair } => self.fetch_needs(&pair, job),
            ProductAction::DownloadAppUpdate => self.download_app_update(job),
            ProductAction::SampleInference { model, prompt } => self.sample(&model, &prompt, job),
            Preflight { model, strict } => self.check_configuration(model.as_deref(), strict),
            ProductAction::SaveCatalog { toml } => self.save_catalog_text(pin, &toml),
            ProductAction::SaveSettings { settings } => self.save_settings(pin, &settings),
            ProductAction::SavePreset { name, args } => self.save_preset(pin, &name, &args),
            RegisterModel { draft } => self.register_model(pin, &draft, job, Ordinary),
            RegisterBackendModel {
                draft,
                reviewed_shards,
            } => self.register_catalog_model(pin, &draft, &reviewed_shards, job),
            ProductAction::EditModel { key, fields } => self.edit_model(pin, &key, &fields),
            ProductAction::ApplyProfileEdits(request) => self.apply_profile_edits(pin, &request),
            ProductAction::SetModelEngine { key, runtime } => self.set_engine(pin, &key, &runtime),
            ProductAction::MoveModels { from, to } => self.move_models(pin, &from, &to),
            ProductAction::SetDefaultModel { key } => self.set_default_model(pin, &key),
            action @ ProductAction::SetVision { .. } => self.set_vision(pin, &action, job),
            ProductAction::RemoveModel {
                key,
                delete_artifact,
            } => self.remove_model(pin, &key, delete_artifact),
            ProductAction::ArchiveModel { key, source } => self.archive(pin, &key, source.as_ref()),
            ProductAction::ArchiveModels { keys } => self.archive_models(pin, &keys),
            ProductAction::UnarchiveModel { key } => self.unarchive_model(pin, &key),
            ProductAction::SetRole { name, model, mode } => {
                set_role(self, pin, &name, &model, mode.as_deref())
            }
            ProductAction::ClearRole { name } => super::roles::clear_role(self, pin, &name),
            ProductAction::AdoptRuntime { registration } => self.adopt_runtime(pin, registration),
            InstallRuntime { plan, runtime } => self.install(pin, &plan, runtime.as_deref(), job),
            ProductAction::RollbackRuntime { id } => self.rollback_runtime(pin, &id),
            ProductAction::RemoveRuntime { id, delete_files } => {
                self.remove_runtime(pin, &id, delete_files)
            }
            ProductAction::StoreCredential { name, value } => store_credential(&name, &value),
            ProductAction::RemoveCredential { name } => remove_credential(&name),
            ProductAction::SetAutostart { enabled } => self.set_autostart_action(enabled),
            ProductAction::ExportCatalog { destination } => self.export_catalog(&destination),
            action @ ProductAction::ExportDiagnostics { .. } => export_action(self, action),
            ProductAction::Control { command } => self.control_action(command, job),
        }
    }

    /// The recipe for `backend`. Without a named build, the build of llama.cpp follows this PC: its
    /// cards from the inventory the service holds, and the libraries found on disk now — the scan
    /// also checks the host's CUDA 13 libraries for PolyStrata on Linux.
    fn find_install_plan(&self, backend: &str, variant: Option<&str>) -> ActionResult {
        let stack = stack_for(backend, recipes::GpuStack::read);
        self.find_install_plan_with(backend, variant, &stack)
    }

    /// [`Self::find_install_plan`] for a PC whose libraries are `stack`.
    pub(super) fn find_install_plan_with(
        &self,
        backend: &str,
        variant: Option<&str>,
        stack: &recipes::GpuStack,
    ) -> ActionResult {
        let hardware = self.inner.snapshot.lock_recover().hardware.clone();
        let facts = recipes::PcFacts {
            hardware: &hardware,
            stack,
        };
        let plan = recipes::find(backend, variant, &facts)?;
        Ok((
            serde_json::to_value(plan).map_err(ProductError::Json)?,
            "Verified install recipe selected".into(),
        ))
    }

    fn refresh(&self) -> ActionResult {
        self.refresh_snapshot()?;
        Ok((json!({"refreshed": true}), "State refreshed".into()))
    }

    fn check_configuration(&self, model: Option<&str>, strict: bool) -> ActionResult {
        let report = self.preflight(model, strict)?;
        self.inner.snapshot.lock_recover().doctor = Some(report.clone());
        if !report.valid {
            return Err(ProductError::PreflightFailed {
                output: report.output,
            });
        }
        Ok((
            serde_json::to_value(report).map_err(ProductError::Json)?,
            "Configuration and inventory checks passed".into(),
        ))
    }

    fn save_catalog_text(&self, pin: &CatalogBinding, toml: &str) -> ActionResult {
        let mut operation = self.begin(pin)?;
        // the whole text is replaced, but only over the file this change was made for as it is now
        operation.hold()?;
        operation.save(toml)?;
        Ok((json!({"saved": true}), "Catalog saved and validated".into()))
    }

    fn save_settings(&self, pin: &CatalogBinding, settings: &Value) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let candidate = catalog::save_settings(&operation.text()?, settings)?;
        operation.save(&candidate)?;
        Ok((json!({"saved": true}), "Settings saved".into()))
    }

    fn save_preset(&self, pin: &CatalogBinding, name: &str, args: &[String]) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let candidate = catalog::save_preset(&operation.text()?, name, args)?;
        operation.save(&candidate)?;
        Ok((json!({"saved": true}), format!("Preset `{name}` saved")))
    }

    fn register_catalog_model(
        &self,
        pin: &CatalogBinding,
        draft: &ModelDraft,
        reviewed_shards: &[String],
        job: &JobHandle,
    ) -> ActionResult {
        let runtime = self
            .snapshot()
            .runtimes
            .into_iter()
            .find(|runtime| runtime.id == draft.runtime_id)
            .ok_or_else(|| ProductError::RuntimeNotInstalled {
                id: draft.runtime_id.clone(),
            })?;
        if runtime.backend != draft.backend {
            return Err(crate::product::CatalogError::WrongBackend {
                runtime: runtime.id,
                actual: runtime.backend,
                requested: draft.backend.clone(),
            }
            .into());
        }
        super::hf::verify_reviewed_shards(&draft.artifact, reviewed_shards, job)?;
        self.register_model(pin, draft, job, Registration::BackendCatalog)
    }

    fn register_model(
        &self,
        pin: &CatalogBinding,
        draft: &ModelDraft,
        job: &JobHandle,
        scope: Registration,
    ) -> ActionResult {
        // A folder that holds one GGUF model is that file to a GGUF engine, and no model to a
        // folder engine: never a card of an engine that cannot read it.
        let draft = &crate::product::folder_model::with_folder_model(draft.clone())?;
        // A file named like a GGUF that is none, or not a whole one, is no model: refused here, in
        // words, and never a card that is "ready" and fails only once it stopped the model that ran.
        let local = draft.model_ref.is_none() || matches!(scope, Registration::BackendCatalog);
        if local
            && let Some((path, fault)) = crate::product::file_fault::artifact_fault(&draft.artifact)
        {
            return Err(crate::product::file_fault::refusal(path, fault));
        }
        self.require_runtime(&draft.runtime_id)?;
        if local && !draft.artifact.exists() {
            return Err(ProductError::ArtifactMissing {
                path: draft.artifact.clone(),
            });
        }
        // A file another card runs is refused before anything is prepared for it: a preparation
        // would leave its folder for a card that is never made (build B acceptance, PolyStrata).
        scope.check(&self.begin(pin)?.text()?, draft)?;
        // A PolyStrata GGUF gets the tokenizer folder its engine needs, before the catalog is
        // opened: the tool reads the file for seconds, and no catalog edit waits for it.
        let draft = &self.with_poly_tokenizer(draft, job)?;
        // A Strata GGUF gets the pack its engine starts from, or the reason Strata cannot run it.
        let draft = &self.with_strata_pack(draft, job)?;
        if let Some(refused) =
            setup_fault(&draft.backend, &draft.fields, &draft.artifact, &draft.key)
        {
            return Err(refused);
        }
        let mut operation = self.begin_roles(pin)?;
        let text = operation.text()?;
        scope.check(&text, draft)?;
        // The row says what the file says it is: its quantisation is in its header, and the name
        // and the repository of a file the library ships are the library's.
        let draft = with_library_name(with_file_defaults(with_file_quant(draft.clone()))?);
        let candidate = catalog::upsert_model(&text, &draft)?;
        orphan_roles::save_without_orphans(&operation, &candidate)?;
        drop(operation);
        let mut result = json!({"model": draft.key});
        // A reader beside the file comes on with it when it fits easily; nothing is downloaded.
        if let Some(decision) = self.auto_vision(pin, &draft.key, Reach::Files, job) {
            result["vision"] = json!(decision.word());
            if let Some(words) = decision.error() {
                result["vision_error"] = json!(words);
            }
        }
        Ok((result, format!("Model `{}` registered", draft.key)))
    }

    fn edit_model(&self, pin: &CatalogBinding, key: &str, fields: &Value) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let candidate = catalog::edit_model(&operation.text()?, key, fields)?;
        operation.save(&candidate)?;
        Ok((json!({"model": key}), "Model profile updated".into()))
    }

    fn set_default_model(&self, pin: &CatalogBinding, key: &str) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let candidate = catalog::set_default(&operation.text()?, key)?;
        operation.save(&candidate)?;
        Ok((
            json!({"default_model": key}),
            "Default model updated".into(),
        ))
    }

    fn remove_model(&self, pin: &CatalogBinding, key: &str, delete_artifact: bool) -> ActionResult {
        let mut operation = self.begin_roles(pin)?;
        let current = operation.text()?;
        let candidate = catalog::remove_model(&current, key)?;
        let owned = if delete_artifact {
            Some(OwnedFiles::of(&current, key).ok_or(ProductError::ArtifactPathUnknown)?)
        } else {
            None
        };
        let roles = orphan_roles::save_without_orphans(&operation, &candidate)?;
        let mut result =
            json!({"removed": key, "artifact_deleted": delete_artifact, "removed_roles": roles});
        if let Some(owned) = owned {
            let removed = owned.delete()?;
            if let (Some(result), Value::Object(files)) = (result.as_object_mut(), removed.value())
            {
                result.extend(files);
            }
        }
        Ok((result, "Model registration removed".into()))
    }

    /// A job that is done the moment it is made, for an action another owner carried out itself:
    /// the desktop core writes the "Start at login" toggle with the tray's own code, and the window
    /// still follows an id to its end.
    pub fn finished_job(
        &self,
        action: &ProductAction,
        result: Value,
        message: &str,
    ) -> crate::product::JobId {
        let label = super::action_label(action);
        let log = self
            .inner
            .paths
            .logs
            .join("jobs")
            .join(format!("{}.log", super::job_slug(&label)));
        let handle = self.inner.jobs.create(label, log);
        handle.succeed(result, message);
        handle.id().to_owned()
    }

    fn set_autostart_action(&self, enabled: bool) -> ActionResult {
        let _guard = self.lock_operations();
        set_autostart(self.inner.autostart_dir.as_deref(), enabled)?;
        let _state = self.lock_state();
        let mut state = self.persisted_state()?;
        state.autostart_enabled = enabled;
        storage::write_json_atomic(&self.inner.paths.state, &state)?;
        self.inner.snapshot.lock_recover().autostart_enabled = enabled;
        let message = if enabled {
            "Autostart enabled for this user"
        } else {
            "Autostart disabled for this user"
        };
        Ok((json!({"enabled": enabled}), message.into()))
    }

    fn export_catalog(&self, destination: &Path) -> ActionResult {
        let portable = catalog::portable_export(&self.catalog_text()?)?;
        // Shared: a portable catalog is made to be handed on, so it gets any new file's mode.
        let warning = write_export(destination, portable.as_bytes(), Mode::Shared)?;
        let exported =
            "A portable catalog without private paths or environment values was exported";
        let message = match warning {
            Some(warning) => format!("{exported}. Warning: {warning}"),
            None => exported.into(),
        };
        Ok((json!({"destination": destination}), message))
    }
}

fn store_credential(name: &str, value: &str) -> ActionResult {
    crate::credentials::store(name, value)
        .map_err(|error| ProductError::Credential(Cause::new(error)))?;
    Ok((
        json!({"credential": name}),
        "Credential saved in the operating-system credential store".into(),
    ))
}

fn remove_credential(name: &str) -> ActionResult {
    crate::credentials::remove(name)
        .map_err(|error| ProductError::Credential(Cause::new(error)))?;
    Ok((
        json!({"credential": name}),
        "Credential removed from the operating-system credential store".into(),
    ))
}

/// The weights file the catalog `text` registers for model `key`: its `file`, under the
/// settings' `model_dir` when that is not absolute. `None` when the catalog does not parse or
/// does not name all of that, so a removal that must delete the file can say it cannot.
pub(super) fn registered_artifact(text: &str, key: &str) -> Option<PathBuf> {
    let root = text.parse::<toml::Table>().ok()?;
    let model_dir = root.get("settings")?.get("model_dir")?.as_str()?;
    let row = root
        .get("models")?
        .as_array()?
        .iter()
        .find(|row| row.get("key").and_then(toml::Value::as_str) == Some(key))?;
    row_artifact(model_dir, row)
}

fn row_artifact(model_dir: &str, row: &toml::Value) -> Option<PathBuf> {
    let file = row.get("file")?.as_str()?;
    (!file.trim().is_empty()).then(|| Path::new(model_dir).join(file))
}

#[derive(Clone, Copy)]
pub(super) enum Registration {
    Ordinary,
    BackendCatalog,
}

impl Registration {
    pub(super) fn check(self, text: &str, draft: &ModelDraft) -> Result<(), ProductError> {
        let root = text
            .parse::<toml::Table>()
            .map_err(crate::product::CatalogError::Parse)?;
        let backend = match self {
            Self::Ordinary => None,
            Self::BackendCatalog => {
                let key_of = |row: &toml::Value| {
                    row.get("key").and_then(toml::Value::as_str) == Some(draft.key.as_str())
                };
                let mut rows = root
                    .get("models")
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten();
                if rows.any(key_of) {
                    return Err(crate::product::CatalogError::ModelKeyInUse {
                        key: draft.key.clone(),
                    }
                    .into());
                }
                Some(draft.backend.as_str())
            }
        };
        if let Some(key) = matching_holder(&root, &draft.artifact, &draft.key, backend) {
            return Err(ProductError::ModelFileTaken {
                path: draft.artifact.clone(),
                key,
            });
        }
        Ok(())
    }
}

/// Removal checks every engine so a shared weights file survives while another card needs it.
pub(super) fn holder_of_file(text: &str, artifact: &Path, key: &str) -> Option<String> {
    matching_holder(&text.parse().ok()?, artifact, key, None)
}

fn matching_holder(
    root: &toml::Table,
    artifact: &Path,
    key: &str,
    backend: Option<&str>,
) -> Option<String> {
    if artifact.as_os_str().is_empty() {
        return None;
    }
    let model_dir = root.get("settings")?.get("model_dir")?.as_str()?;
    let rows = root.get("models")?.as_array()?;
    let wanted = crate::platform::fs::canonical_path(artifact).ok()?;
    rows.iter().find_map(|row| {
        let other = row.get("key")?.as_str()?;
        if other == key
            || row.get("archive").is_some()
            || backend.is_some_and(|family| {
                catalog::kind_of(row).is_some_and(|kind| kind.as_str() != family)
            })
        {
            return None;
        }
        let path = row_artifact(model_dir, row)?;
        (crate::platform::fs::canonical_path(&path).ok()? == wanted).then(|| other.to_owned())
    })
}

/// The libraries of the PC as the plan of `backend` reads them: `read` scans them for llama.cpp,
/// and for PolyStrata's host-linked Linux binary.
pub(super) fn stack_for(
    backend: &str,
    read: impl FnOnce() -> recipes::GpuStack,
) -> recipes::GpuStack {
    match backend.parse::<BackendKind>() {
        Ok(BackendKind::LlamaCpp) => read(),
        Ok(BackendKind::PolyStrata) if cfg!(target_os = "linux") => read(),
        _ => recipes::GpuStack::default(),
    }
}
