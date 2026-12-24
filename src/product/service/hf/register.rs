//! What a download does to the catalog: nothing, unless it was asked to.
//!
//! A download writes one verified file into the models folder and, on its own, never the catalog.
//! The flows of the window that tell the person "added once the checksum matches" — the Hugging
//! Face panel of the Models sheet and of the setup wizard — send the row they showed in
//! `DownloadModel::add`, and then the step after the file is in place is the one `RegisterModel`
//! takes: the row is written through the binding the job is pinned to (`binding::Operation`), so a
//! catalog the daemon has moved off while the bytes came down is refused, not written. That is what
//! lets a download that ends while no panel is open still leave a model, which a panel waiting for
//! the job's end could not promise.
//!
//! Four promises:
//!
//! - **The file is the result, the row is a second fact.** A row that cannot be written (the
//!   catalog moved, the engine is gone, the file is unreadable text) does not undo a verified file:
//!   the job still ends well, its result says `add_error` in words, and the window offers the add
//!   again. A row that was written is `added`, with the key it took.
//! - **No row is replaced, and no name the daemon knows is reused.** The key is a request: the
//!   catalog may have gained a row of that key while the file came down, and a download never
//!   overwrites a row (`RegisterModel` of the same key replaces it, which is the person's own
//!   action). A taken key is numbered, as the window numbers its own. "Taken" is what the daemon
//!   loads, not what the shared file says: the user catalog layers over it and replaces a row of
//!   the same key as a whole, and a key, an alias, a served id and a role name are one namespace
//!   (`config::validate_model_identities`).
//! - **The key is the file's own.** The candidate is loaded as the daemon loads it, and a key that
//!   resolves to another file than the download's is refused with the words, not written.
//! - **Nothing is asked of a download that cannot add.** Everything about the row that needs no
//!   byte is checked before one is requested (`precheck`): the engine, the key and the room its
//!   number may take, the context, the fields and the plain-text secrets, as the write would.
//!
//! The row is built from the file that arrived: its quantisation comes from the GGUF header
//! (`product::registered_quant`) and its `reasoning` capability from the chat template the same
//! bounded reader answers (`product::registered_reasoning`), so a model that thinks is registered as
//! one that thinks for every reader of the catalog, not only for the page that opens the file. A
//! file that says neither leaves the row as the caller drew it.

use super::super::archiving::Origin;
use super::super::orphan_roles;
use super::HfError;
use super::download::Request;
use super::publish::Placed;
use crate::config::{Config, alias_names};
use crate::ident::{self, IdentKind, MAX_KEY_BYTES};
use crate::product::jobs::JobHandle;
use crate::product::registered_name::with_library_name;
use crate::product::registered_quant::with_file_quant;
use crate::product::registered_reasoning::with_file_defaults;
use crate::product::service::vision::Reach;
use crate::product::service::{CatalogBinding, ProductService};
use crate::product::types::{DownloadAdd, ModelDraft};
use crate::product::{ProductError, catalog};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

/// The room a key keeps for the number `free_key` may append (`-9999`), so that a numbered key is
/// never longer than a key may be.
const SUFFIX_BYTES: usize = 5;
/// The highest number `free_key` tries.
const LAST_NUMBER: u32 = 9_999;

/// The refusals that need no byte, found at the start instead of at the end: the engine of the row
/// is installed, the key is a catalog key with room for its number, and the row itself builds (a
/// context of zero, fields that are not an object, a secret in plain text), on an empty catalog and
/// a file that is not there yet. The same things `RegisterModel` would refuse at the end.
pub(super) fn precheck(
    service: &ProductService,
    add: &DownloadAdd,
    file: &str,
    expected: &str,
) -> Result<(), ProductError> {
    ident::validate(
        IdentKind::Key("model key"),
        &add.key,
        MAX_KEY_BYTES - SUFFIX_BYTES,
    )?;
    let runtime = service
        .snapshot()
        .runtimes
        .into_iter()
        .find(|r| r.id == add.runtime_id)
        .ok_or_else(|| ProductError::RuntimeNotInstalled {
            id: add.runtime_id.clone(),
        })?;
    let reader = match Path::new(file).extension().and_then(|ext| ext.to_str()) {
        Some("strata") => Some(("strata", "strata_pack")),
        Some("basalt") => Some(("basalt", "basalt_pack")),
        Some("ninfer") => Some(("ninfer", "ninfer_artifact")),
        _ => None,
    };
    if let Some((backend, format)) = reader
        && (runtime.backend != backend || add.backend != backend)
    {
        return Err(ProductError::EngineCannotReadModel {
            runtime: runtime.id,
            backend: runtime.backend,
            format,
        });
    }
    let own_setup = (runtime.runtime_dir.as_deref())
        .is_some_and(crate::product::service::strata_setup::can_set_up);
    if runtime.backend == "strata" && !own_setup && file.to_ascii_lowercase().contains("inkling") {
        crate::product::service::strata_inkling::supports_download(Path::new(file), expected)?;
        service.inkling_runtime(&runtime)?;
    }
    if runtime.backend == "strata" && file.to_ascii_lowercase().contains("muse-glimmer") {
        // An older Strata does not know the model: said before 15 GB are fetched, not after.
        service.component_plan(&runtime, &crate::product::service::strata_component::MUSE)?;
    }
    let draft = draft_of(add, add.key.clone(), None, Path::new(file), None);
    let row = catalog::upsert_model("", &draft)?;
    catalog::validate_sensitive_env(&row)?;
    Ok(())
}

/// The end of a download: the job's result and its words. Without `add`, the file waits in the
/// models folder and the words say that no model was registered; with it, the row is written and
/// the result carries `added` (the key and the name) or `add_error` (the words).
pub(super) fn finish(
    service: &ProductService,
    pin: &CatalogBinding,
    request: &Request,
    placed: Placed,
    job: &JobHandle,
) -> (Value, String) {
    // The origin is read off the file that arrived, before its parts are split out: the row that
    // is written beside it records where the bytes came from (`[models.source]`).
    let origin = request
        .add
        .is_some()
        .then(|| origin_of(&request.repo, &placed, &request.file));
    let Placed {
        target,
        mut result,
        words,
        ..
    } = placed;
    let Some(add) = &request.add else {
        return (
            Value::Object(result),
            format!("{words}; no model was registered"),
        );
    };
    let arrived = Arrived {
        repo: &request.repo,
        target: &target,
        origin: origin.as_ref(),
        sha256: &request.expected_sha256,
    };
    match add_row(service, pin, add, &arrived, job) {
        Ok(key) => {
            result.insert(
                "added".to_owned(),
                json!({ "key": key, "name": add.display_name }),
            );
            // The picture reader of a model that reads images comes with it when it fits easily.
            if let Some(decision) = service.auto_vision(pin, &key, Reach::Hub, job) {
                result.insert("vision".to_owned(), json!(decision.word()));
                if let Some(words) = decision.error() {
                    result.insert("vision_error".to_owned(), json!(words));
                }
            }
            (
                Value::Object(result),
                format!("{words}; added to your models as `{key}`"),
            )
        }
        Err(error) => {
            result.insert("add_error".to_owned(), json!(error.to_string()));
            // The code of a refusal the window words, so that it offers no retry that cannot help
            // (a file the pack tool refuses stays refused).
            let code = error
                .job_result()
                .and_then(|value| value.get("error_code").cloned());
            if let Some(code) = code {
                result.insert("add_error_code".to_owned(), code);
            }
            (
                Value::Object(result),
                format!(
                    "{words}; the file is in the models folder, and it could not be added to \
                     your models: {error}"
                ),
            )
        }
    }
}

/// The file a download left, and all the row needs of the download that brought it: the repository
/// it asked for, where the file stands now, and the origin the row records beside it
/// (`[models.source]`). One value, because the row is written from exactly these three.
struct Arrived<'a> {
    repo: &'a str,
    target: &'a Path,
    origin: Option<&'a Origin>,
    sha256: &'a str,
}

/// Writes the row for the file that arrived and answers with the key it took.
fn add_row(
    service: &ProductService,
    pin: &CatalogBinding,
    add: &DownloadAdd,
    arrived: &Arrived<'_>,
    job: &JobHandle,
) -> Result<String, ProductError> {
    let draft = draft_of(
        add,
        add.key.clone(),
        Some(arrived.repo),
        arrived.target,
        arrived.origin,
    );
    // Prepare the row with the same engine tools as the local-file register action.
    let draft = service.with_poly_tokenizer(&draft, job)?;
    write_numbered(
        service,
        pin,
        &service.with_strata_verified(&draft, job, Some(arrived.sha256))?,
    )
}

/// The origin of the file that arrived, as `[models.source]` states it: the repository the job
/// named, the revision the hub's listing served the bytes at, the one file, and the digest it
/// verified to — the digest of the listing, which `publish` checked the bytes against.
fn origin_of(repo: &str, placed: &Placed, file: &str) -> Origin {
    let digest = placed
        .result
        .get("sha256")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Origin::of_download(repo, &placed.revision, file, digest)
}

/// Writes the row of `wanted`, which never replaces another: the key is asked for, and the first free
/// one is taken (`wanted-2`, …) against the names the daemon would find in use **now** (the catalog
/// as written at this moment, the user catalog and the overlay layered over it), inside the operation,
/// so that a row another writer adds in the meantime is counted and not replaced. A key that would
/// resolve to another row is refused. Answers the key the row was written under.
///
/// This is the one rule of the download's add (`add_row`) and of a model file the setup found in the
/// models folder (`ProductService::register_found_model`).
pub(in crate::product::service) fn write_numbered(
    service: &ProductService,
    pin: &CatalogBinding,
    wanted: &ModelDraft,
) -> Result<String, ProductError> {
    let mut operation = service.begin_roles(pin)?;
    service.require_runtime(&wanted.runtime_id)?;
    let text = operation.text()?;
    // Before the first load: the loader refuses everything while a role names a model that is gone.
    orphan_roles::clear(&operation, &text)?;
    let taken = taken_names(operation.pin(), &text)?;
    let key = free_key(&taken, &wanted.key)?;
    let draft = with_library_name(with_file_defaults(with_file_quant(ModelDraft {
        key,
        ..wanted.clone()
    }))?);
    let candidate = catalog::upsert_model(&text, &draft)?;
    require_own_row(operation.pin(), &candidate, &draft)?;
    operation.save(&candidate)?;
    Ok(draft.key)
}

fn draft_of(
    add: &DownloadAdd,
    key: String,
    repo: Option<&str>,
    artifact: &Path,
    origin: Option<&Origin>,
) -> ModelDraft {
    ModelDraft {
        key,
        display_name: add.display_name.clone(),
        backend: add.backend.clone(),
        runtime_id: add.runtime_id.clone(),
        artifact: artifact.to_owned(),
        model_ref: repo.map(str::to_owned),
        context: add.context,
        fields: match origin {
            Some(origin) => with_source(&add.fields, origin),
            None => add.fields.clone(),
        },
    }
}

/// The row's fields with `[models.source]` beside them: what a download records, so the card names
/// the repository, the revision, the file and the digest **at the moment it writes the row**. The
/// fields are the row as text, so the table goes in as the nested value the loader reads.
fn with_source(fields: &Value, origin: &Origin) -> Value {
    let mut fields = fields.clone();
    if let Some(object) = fields.as_object_mut() {
        object.insert("source".to_owned(), origin.value());
    }
    fields
}

/// Every name the daemon would find in use in the catalog `text` (a text of the file `pin`
/// names): the keys of the shared file, and, from the catalog loaded as the daemon loads it (the
/// machine overlay and the user catalog layered over it), every key, alias, served id and role
/// name, because they are one namespace. A catalog the daemon cannot load has only its shared keys
/// to give; the validator and `require_own_row` then decide.
fn taken_names(pin: &CatalogBinding, text: &str) -> Result<HashSet<String>, ProductError> {
    let mut taken = catalog::document(text)?
        .models
        .into_iter()
        .map(|model| model.key)
        .collect::<HashSet<_>>();
    if let Ok(config) = pin.load_as_daemon(text) {
        names_of(&config, &mut taken);
    }
    Ok(taken)
}

fn names_of(config: &Config, taken: &mut HashSet<String>) {
    for model in &config.models {
        taken.insert(model.key.clone());
        taken.extend(alias_names(&model.alias).map(str::to_owned));
        if let Some(id) = model.served_model_id.as_deref().map(str::trim)
            && !id.is_empty()
        {
            taken.insert(id.to_owned());
        }
    }
    taken.extend(config.roles.values().map(|role| role.name.clone()));
}

/// `wanted` when no name is taken so, else `wanted-2`, `wanted-3`, …: the first that is free.
pub(super) fn free_key(taken: &HashSet<String>, wanted: &str) -> Result<String, HfError> {
    if !taken.contains(wanted) {
        return Ok(wanted.to_owned());
    }
    (2..=LAST_NUMBER)
        .map(|number| format!("{wanted}-{number}"))
        .find(|candidate| !taken.contains(candidate))
        .ok_or_else(|| HfError::NoFreeKey {
            key: wanted.to_owned(),
        })
}

/// Refuses a candidate whose `draft.key` is not the row of the download as the daemon loads it:
/// a user-catalog row of the same key replaces the shared row as a whole, and then the model
/// the person launches by that key is not the file that came down. A candidate the daemon cannot
/// load is left to the validator.
fn require_own_row(
    pin: &CatalogBinding,
    candidate: &str,
    draft: &ModelDraft,
) -> Result<(), ProductError> {
    let Ok(config) = pin.load_as_daemon(candidate) else {
        return Ok(());
    };
    match config.models.iter().find(|model| model.key == draft.key) {
        Some(model) if Path::new(&model.file) == draft.artifact => Ok(()),
        Some(_) | None => Err(HfError::KeyIsAnotherRow {
            key: draft.key.clone(),
        }
        .into()),
    }
}
