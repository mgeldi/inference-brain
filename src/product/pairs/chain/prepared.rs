//! The model part for a candidate that prepares (`Offer::prepares`): what its steps need beyond
//! the runtime is fetched first (`ProductAction::FetchPrepareNeeds`: llama.cpp's gguf-py), so a
//! need that cannot be met ends the setup before the download; then its model file and its extra
//! files are downloaded without a row, the tool steps run (`ProductAction::PrepareModel`, which
//! skips the steps an earlier run finished), and only then the row is written, with the arguments
//! the candidate states for it. A file that is already whole in the models folder is not fetched
//! again, so "Try again" after a failed preparation goes on at the preparation.
//!
//! A model folder (`Offer::is_folder`: vLLM, FreeToken) takes the same way without the steps: its
//! files are downloaded side by side, and the row names the folder they are in.
//!
//! A row of the candidate that the candidate has moved past (`upgrade::behind`: Swift 1.5 IQ3_S set
//! up before its draft layers) is brought up to date instead (`upgrade_prepared`): its files are
//! there, so nothing is downloaded; the steps not done run, and the options the row lacks are added
//! to it under its own key (`ProductAction::EditModel`).

use super::{Chain, Ready, fields_of};
use crate::product::ProductError;
use crate::product::engine_recommendation::Machine;
use crate::product::pairs::PrepareNeed;
use crate::product::pairs::judge::Pools;
use crate::product::pairs::prepared::{low_ram_args, places, row_fields_on};
use crate::product::pairs::progress::{FailBecause, SetupPart};
use crate::product::pairs::upgrade::{merged_args, row_args};
use crate::product::service::hf::model_target;
use crate::product::types::{
    JobSnapshot, ModelDraft, ModelSummary, ProductAction, ProductSnapshot,
};
use serde_json::json;

impl Chain<'_> {
    /// The model, after its files are here, prepared and registered.
    pub(super) fn prepared_model(&mut self, runtime: &str) -> Result<Ready, ProductError> {
        let (resolved, facts) = (self.resolved, self.door.facts());
        let offer = &resolved.offer;
        if offer.needs(PrepareNeed::GgufPy) {
            let action = ProductAction::FetchPrepareNeeds {
                pair: offer.id.clone(),
            };
            self.sub(SetupPart::Model, FailBecause::Prepare, action)?;
        }
        let files = std::iter::once((&offer.file, resolved.size_bytes, &resolved.sha256)).chain(
            offer
                .extra
                .iter()
                .map(|x| (&x.file, x.size_bytes, &x.sha256)),
        );
        self.span = (0, offer.total_bytes());
        for (file, size, sha256) in files {
            self.fetch(&facts, file, size, sha256)?;
            self.span.0 += size;
        }
        self.span = (0, None);
        if offer.prepares() || offer.is_strata_pack() {
            let pair = offer.id.clone();
            let action = ProductAction::PrepareModel {
                pair,
                runtime: runtime.to_owned(),
            };
            let job = self.sub(SetupPart::Model, FailBecause::Prepare, action)?;
            self.note_optional(&job);
        }
        let key = self.register_prepared(&facts, runtime)?;
        self.progress.model_key = Some(key.clone());
        Ok(Ready::done(key))
    }

    /// The product's row `row` of the candidate, brought up to date: the steps not done run (an
    /// optional one that fails leaves the row as ready as before), and the options of the
    /// candidate's row that it lacks are added under its key. Its key is the model's.
    pub(super) fn upgrade_prepared(
        &mut self,
        runtime: &str,
        row: ModelSummary,
    ) -> Result<Ready, ProductError> {
        let (part, facts) = (SetupPart::Model, self.door.facts());
        let offer = &self.resolved.offer;
        self.progress.model_key = Some(row.key.clone());
        let action = ProductAction::PrepareModel {
            pair: offer.id.clone(),
            runtime: runtime.to_owned(),
        };
        let job = self.sub(part, FailBecause::Prepare, action)?;
        self.note_optional(&job);
        // Steps that ran made files the row names (the draft layers); a launch that started before
        // them does not load them, so the model that runs is restarted unless it says it does.
        let ran = (job.result.as_ref())
            .and_then(|result| result.get("ran"))
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|ran| ran > 0);
        let made = ran && self.progress.optional_failed.is_none();
        self.edited = made && self.door.serving_draft_layers() != Some(true);
        let model = model_target(&facts.paths, &offer.repo, &offer.file)
            .map_err(|error| self.fail(part, FailBecause::AddRow, error.to_string()))?;
        let pools = Pools::of(&Machine::of(&facts.hardware));
        let wanted = row_fields_on(offer, &places(offer, &model), &pools)
            .map_err(|error| self.fail(part, FailBecause::Prepare, error.to_string()))?;
        let now = row_args(&row);
        let args = merged_args(&now, &wanted);
        if args != now {
            let action = ProductAction::EditModel {
                key: row.key.clone(),
                fields: json!({ "args": args }),
            };
            self.sub(part, FailBecause::AddRow, action)?;
            // A restart brings what the steps made; after a failed optional step it brings nothing.
            self.edited |= self.progress.optional_failed.is_none();
        }
        Ok(Ready::done(row.key))
    }

    /// What the preparation `job` says of an optional step that failed (`optional_failed` of its
    /// result: the tool and its own words), kept in the progress for the window to say.
    fn note_optional(&mut self, job: &JobSnapshot) {
        self.progress.optional_failed = (job.result.as_ref())
            .and_then(|result| result.get("optional_failed"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
    }

    /// `file` of the candidate's repository in the models folder: left as it is when whole, else
    /// downloaded (and verified) without a row.
    fn fetch(
        &mut self,
        facts: &ProductSnapshot,
        file: &str,
        size: u64,
        sha256: &str,
    ) -> Result<(), ProductError> {
        let (part, repo) = (SetupPart::Model, self.resolved.offer.repo.clone());
        let target = model_target(&facts.paths, &repo, file)
            .map_err(|error| self.fail(part, FailBecause::Download, error.to_string()))?;
        match std::fs::metadata(&target) {
            Ok(found) if found.len() == size && self.holds(&target, size, sha256)? => {
                return Ok(());
            }
            Ok(_) => {
                let words = format!(
                    "a file named {file} is in the models folder, and it is not this model"
                );
                return Err(self.fail(part, FailBecause::OtherFileThere, words));
            }
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(self.fail(part, FailBecause::Download, source.to_string()));
            }
        }
        let action = ProductAction::DownloadModel {
            repo,
            file: file.to_owned(),
            expected_sha256: sha256.to_owned(),
            add: None,
            parts: Vec::new(),
        };
        self.sub(part, FailBecause::Download, action).map(|_| ())
    }

    /// The row of the prepared model: the candidate's own arguments and nothing else, so the
    /// engine's knowledge stays in the candidate's data.
    fn register_prepared(
        &mut self,
        facts: &ProductSnapshot,
        runtime: &str,
    ) -> Result<String, ProductError> {
        let (part, resolved) = (SetupPart::Model, self.resolved);
        let offer = &resolved.offer;
        let model = model_target(&facts.paths, &offer.repo, &offer.file)
            .map_err(|error| self.fail(part, FailBecause::AddRow, error.to_string()))?;
        let (model, fields) = match model.parent() {
            // A model folder is the folder its files were downloaded into, placed like any pair; one
            // whose candidate states its row's arguments (an Edge0 folder's model options) has those
            // and nothing else, as a prepared model has: its engine places the model itself.
            Some(folder) if offer.is_folder() => {
                let pools = Pools::of(&Machine::of(&facts.hardware));
                let fields = if offer.row_args.is_empty() {
                    fields_of(resolved.placement)
                } else {
                    let mut args = offer.row_args.clone();
                    args.extend(low_ram_args(offer, &pools));
                    json!({ "args": args })
                };
                (folder.to_path_buf(), fields)
            }
            _ if offer.is_strata_pack() => {
                let table = offer
                    .extra
                    .iter()
                    .find(|extra| extra.file.ends_with(".gguf"))
                    .ok_or_else(|| {
                        self.fail(
                            part,
                            FailBecause::Prepare,
                            "The Qwen4 pack requires a PLE table".into(),
                        )
                    })?;
                (
                    model,
                    json!({"capabilities": ["reasoning"], "args":["--ple-file",table.file]}),
                )
            }
            _ if !offer.prepares() && offer.row_args.is_empty() => {
                (model, fields_of(resolved.placement))
            }
            _ => {
                let pools = Pools::of(&Machine::of(&facts.hardware));
                let args = row_fields_on(offer, &places(offer, &model), &pools)
                    .map_err(|error| self.fail(part, FailBecause::Prepare, error.to_string()))?;
                (model, json!({ "args": args }))
            }
        };
        let draft = ModelDraft {
            key: offer.id.clone(),
            display_name: offer.label.clone(),
            backend: resolved.engine().to_owned(),
            runtime_id: runtime.to_owned(),
            artifact: model,
            model_ref: Some(offer.repo.clone()),
            context: resolved.context,
            fields,
        };
        self.door
            .register(&draft)
            .map_err(|error| self.fail(part, FailBecause::AddRow, error.to_string()))
    }
}
