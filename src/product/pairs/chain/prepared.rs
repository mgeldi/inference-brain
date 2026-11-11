//! The model part for a candidate that prepares (`Offer::prepares`): its model file and its extra
//! files are downloaded without a row, the tool steps run (`ProductAction::PrepareModel`, which
//! skips the steps an earlier run finished), and only then the row is written, with the arguments
//! the candidate states for it. A file that is already whole in the models folder is not fetched
//! again, so "Try again" after a failed preparation goes on at the preparation.

use super::Chain;
use crate::product::ProductError;
use crate::product::engine_recommendation::Machine;
use crate::product::pairs::judge::Pools;
use crate::product::pairs::prepared::{places, row_fields};
use crate::product::pairs::progress::{FailBecause, PartState, SetupPart};
use crate::product::pairs::setup::Resolved;
use crate::product::service::hf::model_target;
use crate::product::types::{ModelDraft, ProductAction, ProductSnapshot};
use serde_json::json;

/// The bytes of the model file and of the extra files, the whole one bar shows. Replaced by
/// `Offer::total_bytes()` once that exists.
fn total_bytes(resolved: &Resolved) -> u64 {
    (resolved.offer.extra.iter()).fold(resolved.size_bytes, |sum, x| {
        sum.saturating_add(x.size_bytes)
    })
}

impl Chain<'_> {
    /// The catalog key of the model, after its files are here, prepared and registered.
    pub(super) fn prepared_model(&mut self, runtime: &str) -> Result<String, ProductError> {
        let (resolved, facts) = (self.resolved, self.door.facts());
        let offer = &resolved.offer;
        let files = std::iter::once((&offer.file, resolved.size_bytes, &resolved.sha256)).chain(
            offer
                .extra
                .iter()
                .map(|x| (&x.file, x.size_bytes, &x.sha256)),
        );
        self.span = (0, Some(total_bytes(resolved)));
        for (file, size, sha256) in files {
            self.fetch(&facts, file, size, sha256)?;
            self.span.0 += size;
        }
        self.span = (0, None);
        let pair = offer.id.clone();
        let action = ProductAction::PrepareModel {
            pair,
            runtime: runtime.to_owned(),
        };
        self.sub(SetupPart::Model, FailBecause::Prepare, action)?;
        let key = self.register_prepared(&facts, runtime)?;
        self.progress.model_key = Some(key.clone());
        self.settle(SetupPart::Model, PartState::Done);
        Ok(key)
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
            Ok(found) if found.len() == size => return Ok(()),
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
        let card_mib = Pools::of(&Machine::of(&facts.hardware)).card_mib;
        let args = row_fields(offer, &places(offer, &model), card_mib)
            .map_err(|error| self.fail(part, FailBecause::Prepare, error.to_string()))?;
        let fields = json!({ "args": args });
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
