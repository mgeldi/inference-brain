//! The chain of the one-button setup: the engine, then the model, then the start, each part a
//! product action queued through the door of the process (`SetupDoor`) and followed to its end.
//! Start at `run`.
//!
//! **Every part looks at the facts first**, so that a second press, or "Try again", skips what is
//! done and goes on where the chain stopped:
//!
//! - *Engine.* An engine of the backend that the catalog defines (its block is there, or it comes from the
//!   configuration) is used as it is (`Skipped{AlreadyInstalled}`), the managed one first, then the highest
//!   version. One that is only registered (the catalog is missing, or was made without its block) is asked
//!   for again exactly as the state file holds it, which writes its block and changes nothing about what it
//!   is: a managed install stays managed. Otherwise the plan is looked up and installed.
//! - *Model.* A row of the catalog that names this repository and file, and is available, is used
//!   (`Skipped{AlreadyHere}`), unless it is the product's row of a prepared candidate that has moved
//!   past it (`upgrade::behind`): then the steps not done run and the options it lacks are added
//!   under its key (`prepared::upgrade_prepared`), and a model that runs is restarted. A whole file of the same name and size in the models folder is registered
//!   (`Skipped{FoundInModelsFolder}`: the part downloaded nothing; a part that did is `Done`) under the key
//!   the catalog has free at the moment of the write, which the door numbers inside the write and gives
//!   back; a file of another size, or of another SHA-256 than the hub's (`verify`), stops the part and is
//!   left as it is (`OtherFileThere`). Otherwise the file is downloaded and
//!   its row is added by the download itself (`AddRow` when it cannot be). A catalog of the older format
//!   cannot hold the place of a model that is not wholly on the card, and says so before anything is
//!   downloaded (`OldCatalog`).
//!   A candidate that prepares takes another way (`prepared`): its files, extra ones included, are
//!   downloaded without a row, its tool steps run (`Prepare` when they fail; "Try again" goes on at the
//!   first step not done), and the row is written last, with the candidate's own arguments.
//!   **Images.** Whichever way the row came about (`AlreadyHere` too), a candidate that pins a picture
//!   reader and turns images on for this PC (`vision::images_now`: the reader changes nothing of how the
//!   pair is placed, and the disk has room) gets one more sub-job inside the part, before the part is
//!   settled: `SetVision`, which fetches the reader and switches images on. It never fails the setup:
//!   a failure is kept as `SetupProgress::vision_failed` and the model is ready without it; so is a
//!   disk that no longer has room for the reader when the card said it had (the chain decides again
//!   once the model is on disk). A model folder the Hugging Face tab sets up pins the reader its plan
//!   lists (`folder_offer`), and a reader that is a program of its own on the processor (Edge0's)
//!   is decided by the disk alone (`vision::images_now`): such a folder gets images on whether or not
//!   a shipped candidate sets it up, and an install without the reader program ends well with the
//!   row off and the refusal's words in `vision_failed`.
//! - *Start.* A model that is not this one running is left alone (`Skipped{AnotherModelRuns}`) and
//!   the chain succeeds; otherwise the model is started with the preset `balanced`, and a refusal of
//!   the daemon's memory check is `MemoryCheck`.
//!
//! **Waiting.** A part is one sub-job, looked at every `door.pause()`. The progress of the sub-job is
//! mirrored into the driver job, and a cancel of the driver is passed to the sub-job once. A sub-job
//! that ends cancelled (by the driver, or by someone else) ends the chain cancelled at that part; one
//! that disappears from the store fails the part. A cancel that arrives between two parts ends the
//! chain at the part that was to begin.
//!
//! **Failures** carry the sub-job's own words (`error`, else `message`) and nothing else: the window
//! adds its sentence for the part. Results of sub-jobs are read once, into the typed structs below.

mod prepared;
mod verify;

use super::judge::PROCESSOR_GPU_LAYERS;
use super::offer::Offer;
use super::progress::{FailBecause, PartState, SetupPart, SetupProgress, SkipBecause};
use super::setup::{Resolved, SetupDoor, SetupError};
use super::types::PlacementKind;
use super::vision::{self, ImagesNow};
use super::world::matching_row;
use crate::config::schema_v2::takes_profile;
use crate::product::engine_recommendation::version_numbers;
use crate::product::jobs::JobHandle;
use crate::product::service::hf::model_target;
use crate::product::types::{
    CatalogState, ControlAction, DownloadAdd, InstallPlan, JobSnapshot, JobStage, JobStatus,
    ModelDraft, ProductAction, ProductSnapshot, RuntimeOwnership, RuntimeRegistration,
};
use crate::product::{Cancelled, ProductError};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// What a setup reports when it ends well: the value a client reads and the line the job ends with.
pub(crate) type SetupResult = Result<(Value, String), ProductError>;

/// The preset the model is started with: the one every start of the window uses.
const START_PRESET: &str = "balanced";

/// The prompt batch of a pair whose experts stand in system memory, in tokens a step takes in on
/// both sides: the logical batch (`-b`, the profile's `prefill_chunk`) and the physical one
/// (`-ub`, which the profile has no field for and the row states as its argument).
///
/// Measured 2026-11-03 on an RTX 5090 with a Ryzen 7 9800X3D, llama.cpp b11960, `llama-bench -ngl
/// 99 -ncmoe 99 -fa on -t 8`: at the engine's default batch (`-b 2048 -ub 512`) prompt processing
/// is 931 t/s (Qwen3 30B-A3B) and 1629 t/s (gpt-oss 20B); at `-b 2048 -ub 2048` it is 2951 t/s and
/// 5150 t/s, about 3×, because one step moves the experts' weights over the PCIe bus once for four
/// times the tokens. Decode is unchanged (46.9 and 43.8 t/s), and a 32k-token prompt drops from
/// about 35 s to about 11 s. The card placement needs none of this: its default batch is fast there.
const EXPERTS_PREFILL_TOKENS: u32 = 2_048;

/// The `result` of a setup that ended well, as the driver job carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetupDone {
    /// The candidate's id.
    pub pair: String,
    /// The catalog key of the model.
    pub model_key: String,
    /// Whether the model was asked to start; `false` when another model was running.
    pub started: bool,
}

/// The `result` of an install or an adoption: the id of the registered runtime, and its version
/// when the action says it.
#[derive(Deserialize)]
struct RuntimeDone {
    runtime: String,
    #[serde(default)]
    version: Option<String>,
}

/// The `result` of a download that was asked to add the row.
#[derive(Deserialize)]
struct DownloadOutcome {
    added: Option<Added>,
    add_error: Option<String>,
}

#[derive(Deserialize)]
struct Added {
    key: String,
}

/// The `result` of `SetVision`, as far as the chain reads it: whether the row changed.
#[derive(Deserialize)]
struct VisionDone {
    #[serde(default)]
    changed: bool,
}

/// A model part that has its row: the catalog key, and the state the part ends in once the images
/// step has run.
struct Ready {
    key: String,
    end: PartState,
}

impl Ready {
    fn done(key: String) -> Self {
        Self {
            key,
            end: PartState::Done,
        }
    }

    fn skipped(key: String, because: SkipBecause) -> Self {
        Self {
            key,
            end: PartState::Skipped { because },
        }
    }
}

/// What a part says when the catalog is of the older format: asked before anything is downloaded, because
/// the row could only be refused afterwards.
const OLD_CATALOG_WORDS: &str = "the catalog is a schema 1 file, which holds no profile";

/// The `result` of a failed start, as far as the chain reads it: the daemon's `error_code`.
#[derive(Deserialize)]
struct Refusal {
    error_code: Option<String>,
}

/// The `error_code` of the daemon's memory check (`protocol::error::PREFLIGHT_BLOCKED`).
const MEMORY_CHECK_CODE: &str = crate::protocol::error::PREFLIGHT_BLOCKED;

/// Why a sub-job did not give the part what it needed.
enum Stop {
    Cancelled,
    Failed {
        words: String,
        /// The failed job's result names the memory check.
        memory_check: bool,
    },
}

impl Stop {
    fn failed(words: impl Into<String>) -> Self {
        Self::Failed {
            words: words.into(),
            memory_check: false,
        }
    }
}

/// A sub-job as the chain found it.
enum Waited {
    Settled(Box<JobSnapshot>),
    Gone,
}

/// The chain over one door, one candidate and the driver job that shows it.
struct Chain<'a> {
    door: &'a dyn SetupDoor,
    resolved: &'a Resolved,
    driver: &'a JobHandle,
    progress: SetupProgress,
    /// The bytes of the files before the one that downloads and the bytes of all of them, when one
    /// bar covers several files (`jobs::mirror`); `(0, None)` shows each job as it is.
    span: (u64, Option<u64>),
    /// The model part changed the arguments of a row that may be running (`upgrade_prepared`): a
    /// model that runs is restarted, so that the new line is the one it runs with.
    edited: bool,
}

/// Runs the setup to its end. The driver job shows every transition (`set_setup`) and the progress
/// of the part that runs; the result is a [`SetupDone`], and an error is the part's own words or a
/// cancellation.
pub(crate) fn run(door: &dyn SetupDoor, resolved: &Resolved, driver: &JobHandle) -> SetupResult {
    let mut chain = Chain {
        door,
        resolved,
        driver,
        progress: SetupProgress::begin(&resolved.offer.id, &resolved.offer.label),
        span: (0, None),
        edited: false,
    };
    chain.publish();
    let done = chain.go()?;
    let words = if done.started {
        format!("{} is set up and was asked to start", resolved.label())
    } else {
        format!(
            "{} is set up; another model is running, so it was not started",
            resolved.label()
        )
    };
    let value = serde_json::to_value(&done).map_err(ProductError::Json)?;
    Ok((value, words))
}

impl Chain<'_> {
    fn go(&mut self) -> Result<SetupDone, ProductError> {
        let runtime = self.engine()?;
        let key = self.model(&runtime)?;
        let started = self.start(&key)?;
        Ok(SetupDone {
            pair: self.resolved.offer.id.clone(),
            model_key: key,
            started,
        })
    }

    fn publish(&self) {
        self.driver.set_setup(self.progress.clone());
    }

    /// Marks `part` as the one that runs, unless the driver was cancelled: then it is the part that
    /// was cancelled, and the chain ends.
    fn begin(&mut self, part: SetupPart) -> Result<(), ProductError> {
        self.progress.now = part;
        // the bytes of the part that ended are not the new part's
        self.driver
            .progress(JobStage::Preflight, 0, None, "Preparing the next part");
        let cancelled = self.driver.check_cancelled().is_err();
        let state = if cancelled {
            PartState::Cancelled
        } else {
            PartState::Running
        };
        self.settle(part, state);
        if cancelled {
            return Err(Cancelled.into());
        }
        Ok(())
    }

    fn settle(&mut self, part: SetupPart, state: PartState) {
        *self.progress.part_mut(part) = state;
        self.publish();
    }

    fn skip(&mut self, part: SetupPart, because: SkipBecause) {
        self.settle(part, PartState::Skipped { because });
    }

    /// The error of a part that stopped for `stop`, with the part marked.
    fn stopped(&mut self, part: SetupPart, because: FailBecause, stop: Stop) -> ProductError {
        match stop {
            Stop::Cancelled => {
                self.settle(part, PartState::Cancelled);
                Cancelled.into()
            }
            Stop::Failed {
                words,
                memory_check,
            } => {
                let because = if memory_check {
                    FailBecause::MemoryCheck
                } else {
                    because
                };
                self.fail(part, because, words)
            }
        }
    }

    fn fail(&mut self, part: SetupPart, because: FailBecause, words: String) -> ProductError {
        self.settle(part, PartState::Failed { because });
        SetupError::Failed { words }.into()
    }

    // --- one sub-job -----------------------------------------------------------------------------

    /// Queues `action` and follows it to its end. A failure marks `part` failed for `because`.
    fn sub(
        &mut self,
        part: SetupPart,
        because: FailBecause,
        action: ProductAction,
    ) -> Result<JobSnapshot, ProductError> {
        self.job(action)
            .map_err(|stop| self.stopped(part, because, stop))
    }

    fn job(&self, action: ProductAction) -> Result<JobSnapshot, Stop> {
        // a cancel that arrived while the last part finished: nothing is queued for it
        if self.driver.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        let id = self
            .door
            .queue(action)
            .map_err(|error| Stop::failed(error.to_string()))?;
        let job = match self.wait(&id) {
            Waited::Settled(job) => *job,
            Waited::Gone => return Err(Stop::failed("the job is gone")),
        };
        match job.status {
            JobStatus::Succeeded => Ok(job),
            JobStatus::Cancelled => Err(Stop::Cancelled),
            _ => Err(Stop::Failed {
                words: words_of(&job),
                memory_check: names_memory_check(&job),
            }),
        }
    }

    /// Looks at the job every pause until it ends, showing its progress in the driver; a cancel of
    /// the driver is passed on, once.
    fn wait(&self, id: &str) -> Waited {
        let mut passed_on = false;
        loop {
            if self.driver.is_cancelled() && !passed_on {
                self.door.cancel(id);
                passed_on = true;
            }
            match self.door.job(id) {
                None => return Waited::Gone,
                Some(job) if !matches!(job.status, JobStatus::Queued | JobStatus::Running) => {
                    return Waited::Settled(Box::new(job));
                }
                Some(job) => self.driver.mirror(&job, self.span),
            }
            self.door.pause();
        }
    }

    /// The result of a finished job as `T`; an answer that does not read fails `part`.
    fn read<T: serde::de::DeserializeOwned>(
        &mut self,
        part: SetupPart,
        because: FailBecause,
        job: &JobSnapshot,
    ) -> Result<T, ProductError> {
        match job.result.clone().map(serde_json::from_value::<T>) {
            Some(Ok(value)) => Ok(value),
            _ => Err(self.fail(
                part,
                because,
                "the answer of the job could not be read".into(),
            )),
        }
    }

    // --- the engine ------------------------------------------------------------------------------

    /// The id of the runtime the model will run on.
    fn engine(&mut self) -> Result<String, ProductError> {
        self.begin(SetupPart::Engine)?;
        let facts = self.door.facts();
        let backend = self.resolved.engine();
        if let Some(runtime) = installed(&facts, &self.resolved.offer) {
            self.progress.engine_version = Some(runtime.version.clone());
            self.skip(SetupPart::Engine, SkipBecause::AlreadyInstalled);
            return Ok(runtime.id.clone());
        }
        let made = match recorded(&facts, &self.resolved.offer) {
            Some(registration) => self.adopt(registration.clone())?,
            None => self.install(backend)?,
        };
        self.progress.engine_version = made
            .version
            .or_else(|| version_of(&self.door.facts(), &made.runtime));
        self.settle(SetupPart::Engine, PartState::Done);
        Ok(made.runtime)
    }

    fn adopt(&mut self, registration: RuntimeRegistration) -> Result<RuntimeDone, ProductError> {
        let job = self.sub(
            SetupPart::Engine,
            FailBecause::Install,
            ProductAction::AdoptRuntime { registration },
        )?;
        self.read(SetupPart::Engine, FailBecause::Install, &job)
    }

    fn install(&mut self, backend: &str) -> Result<RuntimeDone, ProductError> {
        let (part, because) = (SetupPart::Engine, FailBecause::Install);
        let found = self.sub(
            part,
            because,
            ProductAction::FindInstallPlan {
                backend: backend.to_owned(),
                variant: None,
            },
        )?;
        let plan = self.read::<InstallPlan>(part, because, &found)?;
        let job = self.sub(
            part,
            because,
            ProductAction::InstallRuntime {
                plan,
                runtime: None,
            },
        )?;
        self.read(part, because, &job)
    }

    // --- the model -------------------------------------------------------------------------------

    /// The catalog key of the model.
    fn model(&mut self, runtime: &str) -> Result<String, ProductError> {
        self.begin(SetupPart::Model)?;
        let ready = self.model_row(runtime)?;
        self.images(&ready.key)?;
        self.settle(SetupPart::Model, ready.end);
        Ok(ready.key)
    }

    /// The row of the model, found, registered, downloaded or prepared; the part is settled by
    /// [`Self::model`] after the images step.
    fn model_row(&mut self, runtime: &str) -> Result<Ready, ProductError> {
        let facts = self.door.facts();
        let offer = &self.resolved.offer;
        let usable_rows = facts.catalog.models.iter().filter(|row| {
            offer.min_engine_version.is_none()
                || facts.runtimes.iter().any(|registered| {
                    registered.id == row.runtime_id && offer.accepts_version(&registered.version)
                })
        });
        if let Some(key) = matching_row(usable_rows, offer) {
            let row = (facts.catalog.models.iter()).find(|row| row.key == key);
            if let Some(row) = row.filter(|row| super::upgrade::behind(row, offer)) {
                return self.upgrade_prepared(runtime, row.clone());
            }
            self.progress.model_key = Some(key.clone());
            return Ok(Ready::skipped(key, SkipBecause::AlreadyHere));
        }
        if !can_hold_place(&facts, self.resolved.placement) {
            return Err(self.fail(
                SetupPart::Model,
                FailBecause::OldCatalog,
                OLD_CATALOG_WORDS.to_owned(),
            ));
        }
        if offer.prepares() || offer.is_folder() || !offer.extra.is_empty() {
            return self.prepared_model(runtime);
        }
        let target = model_target(&facts.paths, &offer.repo, &offer.file).map_err(|error| {
            self.fail(SetupPart::Model, FailBecause::Download, error.to_string())
        })?;
        match std::fs::metadata(&target) {
            Ok(file) => self.found(runtime, &target, file.len()),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => self.download(runtime),
            Err(source) => {
                Err(self.fail(SetupPart::Model, FailBecause::Download, source.to_string()))
            }
        }
    }

    /// A file of the name is in the models folder: it is this model when it is whole, and then only its
    /// row is missing. The row is written under the key the catalog has free at that moment (the door
    /// numbers it inside the write, against the effective catalog), and that key, as the door gives it
    /// back, is the one that is started.
    fn found(&mut self, runtime: &str, target: &Path, length: u64) -> Result<Ready, ProductError> {
        let resolved = self.resolved;
        if length != resolved.size_bytes || !self.holds(target, length, &resolved.sha256)? {
            let words = "a file of this name is in the models folder, and it is not this model";
            return Err(self.fail(SetupPart::Model, FailBecause::OtherFileThere, words.into()));
        }
        let draft = ModelDraft {
            key: resolved.offer.id.clone(),
            display_name: resolved.offer.label.clone(),
            backend: resolved.engine().to_owned(),
            runtime_id: runtime.to_owned(),
            artifact: target.to_path_buf(),
            model_ref: Some(resolved.offer.repo.clone()),
            context: resolved.context,
            fields: fields_of(resolved.placement),
        };
        let key = self.door.register(&draft).map_err(|error| {
            self.fail(SetupPart::Model, FailBecause::AddFound, error.to_string())
        })?;
        self.progress.model_key = Some(key.clone());
        Ok(Ready::skipped(key, SkipBecause::FoundInModelsFolder))
    }

    fn download(&mut self, runtime: &str) -> Result<Ready, ProductError> {
        let resolved = self.resolved;
        let offer = &resolved.offer;
        let add = DownloadAdd {
            key: offer.id.clone(),
            display_name: offer.label.clone(),
            backend: resolved.engine().to_owned(),
            runtime_id: runtime.to_owned(),
            context: resolved.context,
            fields: fields_of(resolved.placement),
        };
        let action = ProductAction::DownloadModel {
            repo: offer.repo.clone(),
            file: offer.file.clone(),
            expected_sha256: resolved.sha256.clone(),
            add: Some(add),
            parts: Vec::new(),
        };
        let job = self.sub(SetupPart::Model, FailBecause::Download, action)?;
        let outcome =
            self.read::<DownloadOutcome>(SetupPart::Model, FailBecause::Download, &job)?;
        match outcome {
            DownloadOutcome {
                added: Some(Added { key }),
                ..
            } => {
                self.progress.model_key = Some(key.clone());
                Ok(Ready::done(key))
            }
            DownloadOutcome { add_error, .. } => {
                let words = add_error.unwrap_or_else(|| "the model was not added".to_owned());
                Err(self.fail(SetupPart::Model, FailBecause::AddRow, words))
            }
        }
    }

    /// The images step of the model part: for a pair that turns images on here, `SetVision` brings
    /// the reader and switches them on. The setup goes on whatever it says (the model is ready
    /// without a reader); only a cancel ends the chain.
    fn images(&mut self, key: &str) -> Result<(), ProductError> {
        match vision::images_now(&self.resolved.offer, &self.door.facts()) {
            ImagesNow::On => {}
            ImagesNow::Off => return Ok(()),
            ImagesNow::DiskShort => {
                // The list may have said "Reads images" while the disk still had room: say why not.
                self.progress.vision_failed = Some(vision::NO_DISK_ROOM.to_owned());
                self.publish();
                return Ok(());
            }
        }
        let action = ProductAction::SetVision {
            key: key.to_owned(),
            on: true,
            file: None,
        };
        match self.job(action) {
            Ok(job) => {
                let done = (job.result)
                    .and_then(|result| serde_json::from_value::<VisionDone>(result).ok());
                // A row that runs is restarted with the line it has now.
                self.edited |= done.is_some_and(|done| done.changed);
            }
            Err(Stop::Cancelled) => {
                self.settle(SetupPart::Model, PartState::Cancelled);
                return Err(Cancelled.into());
            }
            Err(Stop::Failed { words, .. }) => {
                self.progress.vision_failed = Some(words);
                self.publish();
            }
        }
        Ok(())
    }

    // --- the start -------------------------------------------------------------------------------

    /// Whether the model was asked to start.
    fn start(&mut self, key: &str) -> Result<bool, ProductError> {
        self.begin(SetupPart::Start)?;
        match self.door.serving() {
            Some(running) if running != key => {
                self.skip(SetupPart::Start, SkipBecause::AnotherModelRuns);
                return Ok(false);
            }
            Some(_) if !self.edited => {
                // this very model is running (a second press after a finished setup): nothing to do
                self.settle(SetupPart::Start, PartState::Done);
                return Ok(true);
            }
            Some(_) => {
                // it runs with the line its row had before the model part added to it
                let command = ControlAction::Restart;
                let action = ProductAction::Control { command };
                self.sub(SetupPart::Start, FailBecause::Start, action)?;
                self.settle(SetupPart::Start, PartState::Done);
                return Ok(true);
            }
            None => {}
        }
        let command = ControlAction::StartModel {
            model: key.to_owned(),
            preset: START_PRESET.to_owned(),
            port: None,
            override_preflight: false,
        };
        self.sub(
            SetupPart::Start,
            FailBecause::Start,
            ProductAction::Control { command },
        )?;
        self.settle(SetupPart::Start, PartState::Done);
        Ok(true)
    }
}

// --- reading the facts -------------------------------------------------------------------------

/// The registered engine to use of the ones given: the managed one first, then the highest version.
fn best<'a>(
    runtimes: impl Iterator<Item = &'a RuntimeRegistration>,
) -> Option<&'a RuntimeRegistration> {
    runtimes.max_by_key(|runtime| {
        (
            runtime.ownership == RuntimeOwnership::Managed,
            version_numbers(&runtime.version),
            runtime.version.clone(),
        )
    })
}

/// The `[backends.*]` blocks of a catalog text, by id, and nothing else of it.
#[derive(Deserialize)]
struct Blocks {
    #[serde(default)]
    backends: BTreeMap<String, IgnoredAny>,
}

/// Whether the catalog states the block of `runtime`, which the engine needs to run a row: an engine of
/// the configuration always does (the block is where it comes from), and a text that does not parse is
/// left to the write to judge.
fn is_defined(facts: &ProductSnapshot, runtime: &RuntimeRegistration) -> bool {
    if runtime.ownership == RuntimeOwnership::Configured {
        return true;
    }
    if facts.catalog_state != CatalogState::Present {
        return false;
    }
    toml::from_str::<Blocks>(&facts.catalog.toml)
        .map_or(true, |blocks| blocks.backends.contains_key(&runtime.id))
}

/// The engine of `backend` the catalog that is there defines: used as it is, whoever made it.
fn installed<'a>(facts: &'a ProductSnapshot, offer: &Offer) -> Option<&'a RuntimeRegistration> {
    best(facts.runtimes.iter().filter(|runtime| {
        runtime.backend == offer.backend.as_str()
            && offer.accepts_version(&runtime.version)
            && is_defined(facts, runtime)
    }))
}

/// An engine of `backend` that is registered although the catalog does not define it (the catalog is
/// missing, or was made without it): its registration is asked for again exactly as it is held, which
/// writes its block and changes nothing about what it is (`ProductService::adopt_runtime`).
fn recorded<'a>(facts: &'a ProductSnapshot, offer: &Offer) -> Option<&'a RuntimeRegistration> {
    best(facts.runtimes.iter().filter(|runtime| {
        runtime.backend == offer.backend.as_str() && offer.accepts_version(&runtime.version)
    }))
}

fn version_of(facts: &ProductSnapshot, runtime: &str) -> Option<String> {
    facts
        .runtimes
        .iter()
        .find(|registered| registered.id == runtime)
        .map(|registered| registered.version.clone())
}

/// Whether the catalog can take the row of a pair that runs at `placement`: the place of a model that is
/// not wholly on the card is a typed profile, which only a catalog of schema 2 holds. A catalog that is not
/// there yet is made as one, and one whose schema cannot be read is left to the write to judge.
fn can_hold_place(facts: &ProductSnapshot, placement: PlacementKind) -> bool {
    if placement == PlacementKind::Card || facts.catalog_state != CatalogState::Present {
        return true;
    }
    // the loader's own reading of the version key; a text that does not parse is left to the write
    takes_profile(&facts.catalog.toml).unwrap_or(true)
}

/// The words of a job that did not succeed: its error, else its message.
fn words_of(job: &JobSnapshot) -> String {
    job.error
        .as_deref()
        .unwrap_or(&job.message)
        .trim()
        .to_owned()
}

/// Whether the failed job's result is the daemon's memory-check refusal.
fn names_memory_check(job: &JobSnapshot) -> bool {
    job.result
        .clone()
        .and_then(|result| serde_json::from_value::<Refusal>(result).ok())
        .and_then(|refusal| refusal.error_code)
        .is_some_and(|code| code == MEMORY_CHECK_CODE)
}

/// The fields of the row for the place the pair runs: the experts of a mixture-of-experts model in
/// system memory, with the batch that makes that placement read a prompt; no layer on the card for
/// the processor; a card needs none (the engine's own fit decides, and its default batch is fast
/// there). The typed profile of a schema 2 catalog. The profile spells the logical batch
/// (`prefill_chunk`, rendered as `-b`); it has no field for the physical one, so the experts row
/// states `-ub` among its arguments.
pub(super) fn fields_of(placement: PlacementKind) -> Value {
    match placement {
        PlacementKind::Card => json!({}),
        PlacementKind::ExpertsInMemory => json!({
            "profile": {
                "placement": {"moe_experts_in_ram": "all"},
                "prefill_chunk": EXPERTS_PREFILL_TOKENS,
            },
            "args": ["-ub", EXPERTS_PREFILL_TOKENS.to_string()],
        }),
        PlacementKind::Processor => {
            json!({"profile": {"placement": {"gpu_layers": PROCESSOR_GPU_LAYERS}}})
        }
    }
}
