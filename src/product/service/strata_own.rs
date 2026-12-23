//! The pack a Strata row of a person's own model file needs, prepared when the file is added.
//!
//! Strata starts only from a pack folder (`--pack`), which the library's pairs prepare in their
//! setup. A person who chose a file of their own for Strata (the wizard's manual path, the Models
//! "Add model" sheet, a Hugging Face download added to Strata, a found file) used to get a card that
//! every start refused. `RegisterModel` and the download's add now make the row whole: the
//! adapter's rule (`backends::strata_own`) reads the form from the file's header. A model this app
//! has no form for goes to the installed Strata's own setup (`strata_setup`); for a pack the tool runs as the one step of the preparation
//! runner (`prepare_model::prepare`: the runtime's Python, isolated, an owned child with a deadline,
//! the job's log and cancellation, the marker after success, so a second add or a repair reuses the
//! pack). llama.cpp's gguf-py is fetched first where the pack converts (`--compat-bf16`).
//!
//! The row gets the pack, upstream's start settings, the card's reserve and the expert placement
//! upstream's low-RAM rule names for this PC; its context stays the one asked for, at most the
//! file's own. The work folder is `<models>/<key>.prepared`: a file the person chose may lie where
//! nothing may be written. A row of any other engine, a Strata row that names a pack, and a file
//! that is not a GGUF pass as they came.

use super::ProductService;
use super::prepare_model::{Interpreter, PrepareError, environment, failed, prepare};
use crate::backend_kind::BackendKind;
use crate::backend_kind::artifacts::artifact_files;
use crate::backends::strata_own::{self, OwnForm, PackForm};
use crate::launcher::fit::screen_reserve::launch_mib;
use crate::model_file::gguf::{self, GgufFacts, Want};
use crate::product::ProductError;
use crate::product::archive::ToolLog;
use crate::product::engine_recommendation::Machine;
use crate::product::gguf_py;
use crate::product::jobs::JobHandle;
use crate::product::pairs::Run;
use crate::product::types::ModelDraft;
use crate::sync::LockExt;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The interpreter's flags, those of every preparation step.
const ISOLATED: [&str; 3] = ["-B", "-E", "-s"];
/// The option that names the pack.
const PACK: &str = "--pack";

/// The header of the model that decides its form and its placement.
struct Read {
    facts: GgufFacts,
    expert_bytes: Option<u64>,
}

impl ProductService {
    /// `draft` with the pack and the row Strata needs: unchanged for any row but a Strata GGUF that
    /// names no pack, which is refused with the reason when Strata cannot run it.
    pub(super) fn with_strata_pack(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
    ) -> Result<ModelDraft, ProductError> {
        self.with_strata_verified(draft, job, None)
    }

    /// A Hub transfer has already verified the bytes just published. A local file has no proof yet.
    pub(super) fn with_strata_verified(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
        verified: Option<&str>,
    ) -> Result<ModelDraft, ProductError> {
        // Without its lookup table the pack goes to Strata's own setup, which fetches it.
        let table = crate::product::setup_fault::qwen4_table(&draft.artifact, &draft.fields);
        if crate::backends::strata_qwen4::local_pack(&draft.artifact) && table.is_file() {
            if draft.backend != "strata" {
                return Err(ProductError::EngineCannotReadModel {
                    runtime: draft.runtime_id.clone(),
                    backend: draft.backend.clone(),
                    format: "strata_pack",
                });
            }
            super::strata_qwen4::verify_local(draft, verified, job)?;
            self.qwen4_prepare(&draft.runtime_id, &draft.artifact, &table, job)?;
            return Ok(draft.clone());
        }
        if draft
            .artifact
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("strata"))
        {
            if crate::backends::strata_inkling::released(&draft.artifact) {
                return self.inkling_draft(draft, job, verified);
            }
            return self.setup_or(draft, job, |draft| ProductError::EngineCannotReadModel {
                runtime: draft.runtime_id.clone(),
                backend: draft.backend.clone(),
                format: "strata_pack",
            });
        }
        if draft.backend != BackendKind::Strata.as_str()
            || !gguf::named_gguf(&draft.artifact)
            || names_pack(&draft.fields)
            || crate::backends::strata_setup::row(&args_of(&draft.fields))
        {
            return Ok(draft.clone());
        }
        let read = read_model(&draft.artifact)?;
        if read.facts.is_qwen4_35b_a3b()
            && read.facts.nextn_predict_layers == Some(1)
            && !matches!(
                super::strata_qwen4_gguf::released_layout(&draft.artifact),
                Err(ProductError::Prepare(_))
            )
        {
            return self.qwen4_gguf_draft(draft, verified, job);
        }
        let form = match strata_own::own_form(&draft.artifact, &read.facts) {
            OwnForm::Inkling => return self.inkling_draft(draft, job, verified),
            OwnForm::Muse => return self.glimmer_draft(draft, job),
            OwnForm::Pack(form) => form,
            OwnForm::Refused(why) => {
                return self.setup_or(draft, job, |_| ProductError::StrataCannotRun {
                    reason: why.code(),
                    architecture: read.facts.architecture.clone().unwrap_or_default(),
                });
            }
        };
        let pack = self
            .write_pack(draft, form, job)
            .map_err(|error| refused_pack(error, job))?;
        Ok(self.packed_draft(draft, form, &pack, &read))
    }

    /// `draft` prepared by the installed Strata's own setup, which knows the models of its release;
    /// `refusal` for a draft of another engine and a Strata without that setup.
    fn setup_or(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
        refusal: impl Fn(&ModelDraft) -> ProductError,
    ) -> Result<ModelDraft, ProductError> {
        if draft.backend != BackendKind::Strata.as_str() {
            return Err(refusal(draft));
        }
        self.setup_draft(draft, job)?.ok_or_else(|| refusal(draft))
    }

    /// Runs the pack tool of the runtime the draft names, and returns the pack folder.
    fn write_pack(
        &self,
        draft: &ModelDraft,
        form: PackForm,
        job: &JobHandle,
    ) -> Result<PathBuf, PrepareError> {
        let state = self
            .persisted_state()
            .map_err(|error| PrepareError::Model(error.to_string()))?;
        let runtime = &draft.runtime_id;
        let registration = (state.runtimes.iter())
            .find(|candidate| candidate.id == *runtime)
            .ok_or_else(|| PrepareError::NoRuntime {
                id: runtime.clone(),
            })?;
        let runtime_dir =
            (registration.runtime_dir.clone()).ok_or_else(|| PrepareError::NoRuntimeDirectory {
                id: runtime.clone(),
            })?;
        let paths = &self.inner.paths;
        let work = paths.models.join(format!("{}.prepared", draft.key));
        let pack = work.join("pack");
        let run = Run {
            tool: strata_own::PACK_TOOL.to_owned(),
            args: strata_own::pack_args(form, &text(&draft.artifact), &text(&pack)),
            // The index the engine reads the experts by: written last.
            makes: pack.join("native_experts.txt"),
            members: Vec::new(),
            optional: false,
            gguf_py: form.compat_bf16,
            download_bytes: None,
        };
        // The pack that converts asks for gguf-py first, fetched in the one log `prepare` opens.
        let folder = form.compat_bf16.then(|| gguf_py::folder(paths));
        let env = environment(folder.as_deref());
        let again = |log: &ToolLog| gguf_py::ensure(paths, job, Some(log)).map(drop);
        let python = Interpreter {
            program: &registration.program,
            flags: &ISOLATED,
            env: &env,
            before_step: form.compat_bf16.then_some(&again),
        };
        prepare(
            &python,
            &runtime_dir,
            &work,
            std::slice::from_ref(&run),
            job,
        )?;
        Ok(pack)
    }

    /// The draft with the row's arguments: the pack's, then the ones it came with that the pack's
    /// do not set; its context at most the file's own.
    fn packed_draft(
        &self,
        draft: &ModelDraft,
        form: PackForm,
        pack: &Path,
        read: &Read,
    ) -> ModelDraft {
        let machine = Machine::of(&self.inner.snapshot.lock_recover().hardware);
        let card = machine.largest_card_mib().filter(|mib| *mib > 0);
        let context = read
            .facts
            .context_length
            .and_then(|most| u32::try_from(most).ok())
            .map_or(draft.context, |most| draft.context.min(most));
        let hold = read
            .expert_bytes
            .and_then(|bytes| strata_own::expert_hold(bytes, machine.ram_mib, card, context));
        let ours = strata_own::row_args(form, &text(pack), card.map(launch_mib), hold);
        let mut draft = draft.clone();
        draft.context = context;
        let kept = kept_args(&draft.fields, &ours);
        let args = ours.into_iter().chain(kept).map(Value::from).collect();
        match draft.fields.as_object_mut() {
            Some(fields) => {
                fields.insert("args".to_owned(), Value::Array(args));
            }
            None => draft.fields = serde_json::json!({ "args": args }),
        }
        draft
    }
}

/// Why the pack was not made: the pack tool's own last words where it ran and refused the file
/// (`strata_cannot_pack`), else the preparation's error as it stands (a cancel stays a cancel).
fn refused_pack(error: PrepareError, job: &JobHandle) -> ProductError {
    let tool_refused = matches!(
        &error,
        PrepareError::Step { source, .. }
            if !matches!(source, crate::product::archive::ArchiveError::Cancelled(_))
    );
    match tool_refused
        .then(|| super::prepare_model::tool_words_of(job))
        .flatten()
    {
        Some(words) => ProductError::StrataCannotPack { words },
        None => failed(error),
    }
}

/// The header of the model's first file, and the bytes of its routed experts over every shard
/// (`None` when a shard cannot be weighed: the placement then stays upstream's default).
fn read_model(artifact: &Path) -> Result<Read, ProductError> {
    let unreadable = |error: gguf::GgufError| ProductError::ModelFileUnsound {
        path: artifact.to_path_buf(),
        fault: "unreadable",
        reason: error.to_string(),
    };
    let facts = gguf::read(artifact, Want::Metadata).map_err(unreadable)?;
    let shards = (artifact_files(artifact).iter())
        .map(|shard| gguf::read(shard, Want::TensorWeights).ok())
        .collect::<Option<Vec<_>>>();
    let expert_bytes = shards
        .as_deref()
        .and_then(gguf::weights_of_shards)
        .map(|weights| weights.expert_bytes);
    Ok(Read {
        facts,
        expert_bytes,
    })
}

fn args_of(fields: &Value) -> Vec<String> {
    (fields
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten())
    .filter_map(|arg| arg.as_str().map(str::to_owned))
    .collect()
}

/// Whether the row's arguments already name a pack.
fn names_pack(fields: &Value) -> bool {
    (fields.get("args").and_then(Value::as_array)).is_some_and(|args| {
        args.iter()
            .filter_map(Value::as_str)
            .any(|arg| arg == PACK || arg.starts_with("--pack="))
    })
}

/// The arguments the row came with, less every option the pack's arguments set (`--name value` and
/// `--name=value`).
fn kept_args(fields: &Value, ours: &[String]) -> Vec<String> {
    let set = |name: &str| name.starts_with("--") && ours.iter().any(|ours| ours == name);
    let given = (fields.get("args").and_then(Value::as_array))
        .map(|args| (args.iter().filter_map(Value::as_str)).collect::<Vec<_>>())
        .unwrap_or_default();
    let mut kept = Vec::new();
    let mut skip_value = false;
    for arg in given {
        if std::mem::take(&mut skip_value) && !arg.starts_with("--") {
            continue;
        }
        let name = arg.split_once('=').map_or(arg, |(name, _)| name);
        if set(name) {
            skip_value = !arg.contains('=');
            continue;
        }
        kept.push(arg.to_owned());
    }
    kept
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_row_names_a_pack_in_either_spelling() {
        assert!(names_pack(&json!({"args": ["--pack", "p"]})));
        assert!(names_pack(&json!({"args": ["--pack=p"]})));
        assert!(!names_pack(&json!({"args": ["--package"]})));
        assert!(!names_pack(&json!({})));
    }

    #[test]
    fn the_given_arguments_keep_only_what_the_pack_does_not_set() {
        let ours = ["--pack", "p", "--kv", "int8", "--resident-experts"].map(str::to_owned);
        let fields = json!({"args": [
            "--kv", "q4_0", "--temperature", "0.6", "--kv=k8v4", "--resident-experts", "--top-k", "20"
        ]});
        assert_eq!(
            kept_args(&fields, &ours),
            ["--temperature", "0.6", "--top-k", "20"]
        );
    }
}
