//! Prepares a Muse Glimmer GGUF for Strata: the shape engine is fetched when the runtime has none
//! (`strata_component`), and that engine writes the tokenizer the server needs out of the file.

use super::ProductService;
use super::strata_component::MUSE;
use crate::backends::strata_glimmer::{self as glimmer, TOKENIZER};
use crate::control_error::Cause;
use crate::launch::argv::filter_options;
use crate::product::ProductError;
use crate::product::archive::ToolLog;
use crate::product::jobs::JobHandle;
use crate::product::types::{JobStage, ModelDraft};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
#[error("Strata wrote no complete tokenizer of this Muse Glimmer file at {}", .0.display())]
struct TokenizerIncomplete(PathBuf);

impl ProductService {
    /// `draft` as a row of the Muse engine, with its tokenizer written.
    pub(super) fn glimmer_draft(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
    ) -> Result<ModelDraft, ProductError> {
        let (_, component) = self.with_component(&draft.runtime_id, &MUSE, job)?;
        let work = self.prepared_dir(draft);
        let folder = work.join("glimmer-tokenizer");
        if !ready(&folder) {
            std::fs::create_dir_all(&work)?;
            let stage = work.join(format!("glimmer-staging-{}", job.id()));
            let result = export(&component, &draft.artifact, (&stage, &folder), job);
            // best effort: a published tokenizer has left the folder, a failed one is not kept.
            let _ = std::fs::remove_dir_all(&stage);
            result?;
        }
        Ok(row(draft, &folder))
    }
}

fn export(
    component: &Path,
    model: &Path,
    (stage, folder): (&Path, &Path),
    job: &JobHandle,
) -> Result<(), ProductError> {
    job.running(JobStage::Preparing, "Preparing the Muse Glimmer tokenizer");
    std::fs::create_dir_all(stage)?;
    let args = [
        "--export-tokenizer".to_owned(),
        model.display().to_string(),
        stage.display().to_string(),
    ];
    ToolLog::open(job)?.run(
        &glimmer::program(component),
        &args,
        Duration::from_secs(300),
        job,
    )?;
    if !ready(stage) {
        return Err(ProductError::Prepare(Cause::new(TokenizerIncomplete(
            folder.to_path_buf(),
        ))));
    }
    if !ready(folder) {
        // What stands there is no whole tokenizer: an export that was cut off.
        if folder.exists() {
            std::fs::remove_dir_all(folder)?;
        }
        std::fs::rename(stage, folder)?;
    }
    Ok(())
}

fn ready(folder: &Path) -> bool {
    [
        "vocab.json",
        "merges.txt",
        "token_type.json",
        "tokenizer.json",
        "chat_template.jinja",
    ]
    .iter()
    .all(|name| folder.join(name).is_file())
}

fn row(draft: &ModelDraft, tokenizer: &Path) -> ModelDraft {
    let mut row = draft.clone();
    let given: Vec<String> = (row.fields.get("args").and_then(|args| args.as_array()))
        .into_iter()
        .flatten()
        .filter_map(|arg| arg.as_str().map(str::to_owned))
        .collect();
    let mut args = filter_options(&given, &[TOKENIZER]);
    args.extend([TOKENIZER.to_owned(), tokenizer.display().to_string()]);
    if row.fields.is_null() {
        row.fields = json!({});
    }
    row.fields["args"] = json!(args);
    row
}
