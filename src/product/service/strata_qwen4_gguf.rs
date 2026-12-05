//! Prepare the two-shard Qwen4 GGUF layout with Strata Control's own converter and packer.
//! Each source digest has its own output. A failed conversion or a concurrent add cannot
//! publish half a pack or reuse tensors prepared from another fine-tune under the same key.

use super::ProductService;
use crate::backends::strata_qwen4 as qwen;
use crate::control_error::Cause;
use crate::model_file::gguf::{self, Want};
use crate::product::archive::{self, ToolLog};
use crate::product::jobs::JobHandle;
use crate::product::types::{JobStage, ModelDraft, RuntimeRegistration};
use crate::product::{Cancelled, ProductError};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
enum CustomError {
    #[error(
        "This Qwen4 GGUF needs a first trunk shard and a second shard containing only its PLE tensor. Use llama.cpp for the single-file layout."
    )]
    Layout,
    #[error("Repair or update Strata to install the Qwen4 GGUF engine and preparation tools.")]
    Tools,
    #[error(
        "Preparing the Qwen4 trunk and pack needs about {needed} bytes free on the models drive; {free} bytes are available."
    )]
    Space { needed: u64, free: u64 },
    #[error("Strata did not produce the complete Qwen4 pack and tokenizer at {}",.0.display())]
    Incomplete(PathBuf),
}
fn failed(e: CustomError) -> ProductError {
    ProductError::Prepare(Cause::new(e))
}

fn released_layout(first: &Path) -> Result<PathBuf, ProductError> {
    let files = crate::backend_kind::artifacts::artifact_files(first);
    let [one, two] = files.as_slice() else {
        return Err(failed(CustomError::Layout));
    };
    if one != first {
        return Err(failed(CustomError::Layout));
    }
    if !two.is_file() {
        return Err(ProductError::ArtifactMissing { path: two.clone() });
    }
    let weights = gguf::read(two, Want::TensorWeights)
        .ok()
        .and_then(|f| f.weights);
    if !weights.is_some_and(|w| w.tensors == 1 && w.table_bytes > 0) {
        return Err(failed(CustomError::Layout));
    }
    Ok(two.clone())
}

impl ProductService {
    pub(super) fn qwen4_gguf_draft(
        &self,
        draft: &ModelDraft,
        verified: Option<&str>,
        job: &JobHandle,
    ) -> Result<ModelDraft, ProductError> {
        released_layout(&draft.artifact)?;
        let runtime = self.qwen4_component(&draft.runtime_id, job)?;
        let component = runtime
            .runtime_dir
            .as_deref()
            .map(|root| root.join(qwen::DIRECTORY))
            .ok_or_else(|| failed(CustomError::Tools))?;
        if !qwen::gguf_program(&component).is_file() {
            return Err(failed(CustomError::Tools));
        }
        let digest = match verified {
            Some(value) => value.to_owned(),
            None => {
                job.running(
                    JobStage::Verifying,
                    "Checking the source for the Qwen4 pack",
                );
                archive::digest_of(
                    crate::platform::fs::open_regular_within(&draft.artifact, u64::MAX)?,
                    || job.is_cancelled(),
                )?
                .ok_or(Cancelled)?
            }
        };
        let parent = self
            .inner
            .paths
            .models
            .join(format!("{}.prepared", draft.key));
        let work = parent.join(format!("qwen4-0.1.75-{digest}"));
        if !ready(&work) {
            std::fs::create_dir_all(&parent)?;
            check_space(
                std::fs::metadata(&draft.artifact)?.len(),
                crate::platform::fs::free_bytes(&parent)?,
            )?;
            let stage = parent.join(format!("qwen4-staging-{}", job.id()));
            std::fs::create_dir(&stage)?;
            let result = self.publish_qwen4_gguf(&runtime, (&stage, &work), &draft.artifact, job);
            // best effort: preserve the first tool or publication error.
            let _ = std::fs::remove_dir_all(&stage);
            result?;
        }
        Ok(row(draft, &work))
    }

    fn publish_qwen4_gguf(
        &self,
        runtime: &RuntimeRegistration,
        (stage, work): (&Path, &Path),
        first: &Path,
        job: &JobHandle,
    ) -> Result<(), ProductError> {
        let root = runtime
            .runtime_dir
            .as_deref()
            .ok_or_else(|| failed(CustomError::Tools))?;
        if !root.join("tools/qwen4_split_gguf.py").is_file() {
            return Err(failed(CustomError::Tools));
        }
        let args = [
            "-I".into(),
            "-B".into(),
            "-c".into(),
            include_str!("strata_qwen4_prepare.py").into(),
            root.display().to_string(),
            first.display().to_string(),
            stage.display().to_string(),
            work.display().to_string(),
        ];
        job.running(
            JobStage::Preparing,
            "Preparing the Qwen4 GGUF trunk, expert pack and tokenizer",
        );
        ToolLog::open(job)?.run(&runtime.program, &args, Duration::from_secs(3600), job)?;
        if !ready(stage) {
            return Err(failed(CustomError::Incomplete(stage.into())));
        }
        let _guard = self.lock_operations();
        self.check_qwen4_runtime(runtime)?;
        job.check_cancelled()?;
        if !ready(work) {
            std::fs::rename(stage, work)?;
        }
        Ok(())
    }
}

/// Upstream's trunk is at most the first shard for this layout. Its measured companion
/// packs need around 0.8 GB (IQ/Q4/Q5/Q6), or 3.63 GB for the 38.8 GB Q8 trunk.
fn check_space(first: u64, free: u64) -> Result<(), ProductError> {
    let needed = first.saturating_add(first.div_ceil(10).max(1 << 30));
    if free < needed {
        return Err(failed(CustomError::Space { needed, free }));
    }
    Ok(())
}

fn ready(work: &Path) -> bool {
    [
        "trunk.gguf",
        "expert-profile.bin",
        "pack/dense.bin",
        "pack/index.txt",
        "pack/native_experts.txt",
        "pack/tokenizer/tokenizer.json",
        "pack/tokenizer/vocab.json",
        "pack/tokenizer/merges.txt",
        "pack/tokenizer/chat_template.jinja",
        "pack/tokenizer/token_type.json",
    ]
    .iter()
    .all(|member| work.join(member).is_file())
}

fn row(draft: &ModelDraft, work: &Path) -> ModelDraft {
    let mut row = draft.clone();
    let given = row
        .fields
        .get("args")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut args = crate::launch::argv::filter_options(&given, &[qwen::GGUF_FLAG]);
    args.extend([qwen::GGUF_FLAG.into(), work.display().to_string()]);
    row.fields["args"] = json!(args);
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{TempDir, gguf::Gguf};

    #[test]
    fn separate_ple_is_required_and_another_trunk_shard_is_not_a_ple() {
        let t = TempDir::new("strata-qwen4-custom-ple");
        let one = t.write("fine-00001-of-00002.gguf", b"shard1");
        assert!(matches!(
            released_layout(&one),
            Err(ProductError::ArtifactMissing { .. })
        ));
        let shard = |tensor: &str| {
            Gguf::new()
                .tensor(tensor, &[4, 4], 0, 0)
                .tail(vec![0; 128])
                .bytes()
        };
        let two = t.write(
            "fine-00002-of-00002.gguf",
            shard("blk.0.ffn_gate_exps.weight"),
        );
        assert!(released_layout(&one).is_err());
        t.write(&two, shard("per_layer_token_embd.weight"));
        assert_eq!(released_layout(&one).unwrap(), two);
        assert!(released_layout(&two).is_err());
        assert!(released_layout(&t.join("fine.gguf")).is_err());
        assert!(check_space(24_719_106_144, 25_000_000_000).is_err());
        assert!(check_space(24_719_106_144, 28_000_000_000).is_ok());
    }
}
