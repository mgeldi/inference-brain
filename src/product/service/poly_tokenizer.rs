//! The tokenizer folder a PolyStrata row needs, written when a model file is added.
//!
//! PolyStrata starts only with `--tokenizer <folder>`, the folder its runtime's
//! `tools/strata_tokenizer.py --gguf <model> --out <folder>` writes out of the GGUF (a hub
//! repository's tokenizer has no `token_type.json`; `backend_kind::artifacts`). A person who chose a
//! file had to run that tool and type the argument. `RegisterModel` now does it for a
//! PolyStrata GGUF whose row names no tokenizer: before the catalog is touched, the tool runs as the
//! one step of the preparation runner (`prepare_model::prepare`: the runtime's Python, isolated, an
//! owned child with a deadline, the job's log and cancellation, and the marker `tokenizer/vocab.json.done` after
//! success, so a second add under the same key reuses the folder), and the row gets `--tokenizer`
//! with the folder. Whether the folder holds what the engine loads is the launch's check, as for a
//! folder a person names.
//!
//! The folder is `<models>/<key>.prepared/tokenizer`: the models folder is the product's own, and a
//! file the person chose may lie where nothing may be written. Every other row is registered as it
//! came.

use super::ProductService;
use super::prepare_model::{Interpreter, PrepareError, failed, prepare};
use crate::backend_kind::BackendKind;
use crate::product::ProductError;
use crate::product::jobs::JobHandle;
use crate::product::pairs::Run;
use crate::product::types::ModelDraft;
use serde_json::Value;
use std::path::PathBuf;

/// The tool, below the runtime's directory.
const TOOL: &str = "tools/strata_tokenizer.py";
/// The engine option that names the folder.
const OPTION: &str = "--tokenizer";
/// The interpreter's flags, those of every preparation step.
const ISOLATED: [&str; 3] = ["-B", "-E", "-s"];

impl ProductService {
    /// `draft` with the `--tokenizer` its engine needs: unchanged for any row but a PolyStrata GGUF
    /// that names none, which gets the folder its runtime's tool writes out of the file.
    pub(super) fn with_poly_tokenizer(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
    ) -> Result<ModelDraft, ProductError> {
        let gguf = draft
            .artifact
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"));
        if draft.backend != BackendKind::PolyStrata.as_str() || !gguf || names_tokenizer(draft) {
            return Ok(draft.clone());
        }
        let folder = self.write_tokenizer(draft, job).map_err(failed)?;
        let mut draft = draft.clone();
        let fields = draft.fields.as_object_mut();
        if let Some(fields) = fields {
            let args = fields
                .entry("args")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(args) = args.as_array_mut() {
                args.push(Value::from(OPTION));
                args.push(Value::from(folder.to_string_lossy().into_owned()));
            }
        } else {
            draft.fields = serde_json::json!({ "args": [OPTION, folder] });
        }
        Ok(draft)
    }

    /// Runs the tool of the runtime the draft names, and returns the folder it wrote.
    pub(super) fn write_tokenizer(
        &self,
        draft: &ModelDraft,
        job: &JobHandle,
    ) -> Result<PathBuf, PrepareError> {
        let runtime = &draft.runtime_id;
        let registration = self
            .snapshot()
            .runtimes
            .into_iter()
            .find(|candidate| candidate.id == *runtime)
            .ok_or_else(|| PrepareError::NoRuntime {
                id: runtime.clone(),
            })?;
        let runtime_dir =
            (registration.runtime_dir.clone()).ok_or_else(|| PrepareError::NoRuntimeDirectory {
                id: runtime.clone(),
            })?;
        let work = self.prepared_dir(draft);
        // The tool writes `<out>/tokenizer/`: `--out` is the work folder, the row names the folder
        // below it.
        let folder = work.join("tokenizer");
        let model = draft.artifact.to_string_lossy().into_owned();
        let run = Run {
            tool: if crate::backends::polystrata::has_terminal_directory(&runtime_dir) {
                format!("terminal/{TOOL}")
            } else {
                TOOL.into()
            },
            args: vec![
                "--gguf".into(),
                model,
                "--out".into(),
                work.to_string_lossy().into_owned(),
            ],
            // The file the engine opens first: the step is done when the folder holds it.
            makes: folder.join("vocab.json"),
            members: Vec::new(),
            optional: false,
            gguf_py: false,
            download_bytes: None,
        };
        let python = Interpreter {
            program: &registration.program,
            flags: &ISOLATED,
            env: &[],
            before_step: None,
        };
        prepare(
            &python,
            &runtime_dir,
            &work,
            std::slice::from_ref(&run),
            job,
        )?;
        Ok(folder)
    }

    /// The folder what is made of a draft's file is kept in.
    pub(super) fn prepared_dir(&self, draft: &ModelDraft) -> PathBuf {
        // A verified Hub file may be registered under a numbered key. Anchor its tokenizer
        // beside that file so two downloads requesting the same key cannot share one tokenizer.
        let models = &self.inner.paths.models;
        if draft.fields.get("source").is_some() && draft.artifact.starts_with(models) {
            draft.artifact.with_extension("prepared")
        } else {
            models.join(format!("{}.prepared", draft.key))
        }
    }
}

/// Whether the draft's arguments already name a tokenizer folder.
fn names_tokenizer(draft: &ModelDraft) -> bool {
    (draft.fields.get("args").and_then(Value::as_array))
        .is_some_and(|args| args.iter().any(|arg| arg.as_str() == Some(OPTION)))
}
