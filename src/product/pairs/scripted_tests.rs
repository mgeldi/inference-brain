//! A door the tests of the one-button setup drive the chain with: it answers what the chain asks of
//! its process from a script, with no thread, no sleeping and no service. Each action the chain
//! queues takes the next [`Reply`] of the script, and the successive looks at the job that follows
//! are the reply's own; `pause` counts the looks and lets a test act between two of them (cancel
//! the driver at the third pause, say).

use super::setup::{SetupDoor, SetupError};
use crate::product::types::{
    CatalogState, JobId, JobSnapshot, JobStage, JobStatus, ModelDraft, ModelSummary, ProductAction,
    ProductSnapshot, RuntimeOwnership, RuntimeRegistration,
};
use crate::product::{ProductPaths, ProductPlatform};
use crate::sync::LockExt;
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;

const EMPTY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/desktop/ui/src/api/scenarios/empty.json"
);

/// What changes in the product when the job is queued: a runtime registered, a row added.
pub(super) type Effect = Box<dyn FnOnce(&mut ProductSnapshot) + Send>;

/// What the door does for one action the chain queues.
pub(super) enum Reply {
    /// The queue itself is refused, in these words.
    Refuse(String),
    /// A job is made; the script says how it goes.
    Job(Script),
}

/// The life of one job: the successive looks at it (the last repeats), what it changes in the
/// product, and what it becomes when it is cancelled.
pub(super) struct Script {
    looks: Vec<JobSnapshot>,
    effect: Option<Effect>,
    on_cancel: Option<Box<JobSnapshot>>,
    gone: bool,
}

pub(super) fn job(
    status: JobStatus,
    stage: JobStage,
    message: &str,
    result: Option<Value>,
) -> JobSnapshot {
    let failed = matches!(status, JobStatus::Failed);
    JobSnapshot {
        id: String::new(),
        label: "scripted".into(),
        stage,
        status,
        progress: None,
        downloaded_bytes: 0,
        total_bytes: None,
        message: message.into(),
        log_path: PathBuf::new(),
        error: failed.then(|| message.into()),
        result,
        setup: None,
    }
}

impl Reply {
    /// A job that has succeeded at the first look, with this result.
    pub(super) fn done(result: Value) -> Self {
        Self::looks(vec![job(
            JobStatus::Succeeded,
            JobStage::Complete,
            "done",
            Some(result),
        )])
    }

    /// A job that runs for `running` looks (with these bytes of `total`, when it downloads) and then
    /// succeeds with this result.
    pub(super) fn slow(running: &[(u64, u64)], result: Value) -> Self {
        let mut looks = running
            .iter()
            .map(|(done, total)| {
                let mut look = job(
                    JobStatus::Running,
                    JobStage::Downloading,
                    "downloading",
                    None,
                );
                look.downloaded_bytes = *done;
                look.total_bytes = Some(*total);
                look.progress = Some(*done as f32 / *total as f32);
                look
            })
            .collect::<Vec<_>>();
        looks.push(job(
            JobStatus::Succeeded,
            JobStage::Complete,
            "done",
            Some(result),
        ));
        Self::looks(looks)
    }

    /// A job that fails with these words.
    pub(super) fn fails(words: &str) -> Self {
        Self::looks(vec![job(
            JobStatus::Failed,
            JobStage::Complete,
            words,
            None,
        )])
    }

    /// A job that fails with these words and this result (the memory check's refusal).
    pub(super) fn fails_with(words: &str, result: Value) -> Self {
        Self::looks(vec![job(
            JobStatus::Failed,
            JobStage::Complete,
            words,
            Some(result),
        )])
    }

    /// A job that ended cancelled, not by the chain.
    pub(super) fn cancelled() -> Self {
        Self::looks(vec![job(
            JobStatus::Cancelled,
            JobStage::Complete,
            "operation cancelled",
            None,
        )])
    }

    /// A job that runs until it is cancelled, and then ends cancelled.
    pub(super) fn hangs() -> Self {
        Self::Job(Script {
            looks: vec![job(
                JobStatus::Running,
                JobStage::Downloading,
                "working",
                None,
            )],
            effect: None,
            on_cancel: Some(Box::new(job(
                JobStatus::Cancelled,
                JobStage::Complete,
                "operation cancelled",
                None,
            ))),
            gone: false,
        })
    }

    /// A job the store forgets: it is answered an id and then found nowhere.
    pub(super) fn vanishes() -> Self {
        Self::Job(Script {
            looks: Vec::new(),
            effect: None,
            on_cancel: None,
            gone: true,
        })
    }

    fn looks(looks: Vec<JobSnapshot>) -> Self {
        Self::Job(Script {
            looks,
            effect: None,
            on_cancel: None,
            gone: false,
        })
    }

    /// The same reply, with a change of the product when the job is queued.
    pub(super) fn changing(
        mut self,
        effect: impl FnOnce(&mut ProductSnapshot) + Send + 'static,
    ) -> Self {
        if let Self::Job(script) = &mut self {
            script.effect = Some(Box::new(effect));
        }
        self
    }
}

struct Live {
    looks: VecDeque<JobSnapshot>,
    last: Option<JobSnapshot>,
    on_cancel: Option<Box<JobSnapshot>>,
}

struct Inner {
    facts: ProductSnapshot,
    serving: Option<String>,
    /// What the serving launch says of its draft layers (`serving_draft_layers`).
    draft_layers: Option<bool>,
    replies: VecDeque<Reply>,
    jobs: HashMap<JobId, Live>,
    queued: Vec<ProductAction>,
    cancelled: Vec<JobId>,
    pauses: usize,
    next: u64,
    /// The drafts the chain registered, as it asked for them.
    registered: Vec<ModelDraft>,
    /// Names in use that the snapshot of the facts does not show: a row of the user catalog, an alias,
    /// or a row another writer adds between the look and the write.
    also_taken: Vec<String>,
    /// The words a registration is refused with.
    refuse_register: Option<String>,
}

/// The scripted door.
pub(super) struct Scripted {
    inner: Mutex<Inner>,
    on_pause: Mutex<Option<PauseHook>>,
}

/// Runs `then` after each pause, with the number of pauses so far.
type PauseHook = Box<dyn FnMut(usize) + Send>;

impl Scripted {
    /// A door over `facts` with these replies, in the order the chain queues its actions.
    pub(super) fn new(facts: ProductSnapshot, replies: Vec<Reply>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                facts,
                serving: None,
                draft_layers: None,
                replies: replies.into(),
                jobs: HashMap::new(),
                queued: Vec::new(),
                cancelled: Vec::new(),
                pauses: 0,
                next: 0,
                registered: Vec::new(),
                also_taken: Vec::new(),
                refuse_register: None,
            }),
            on_pause: Mutex::new(None),
        }
    }

    pub(super) fn serving_model(self, key: &str) -> Self {
        self.inner.lock_recover().serving = Some(key.to_owned());
        self
    }

    /// The serving launch says whether it loads draft layers.
    pub(super) fn serving_draft_layers_as(self, loads: bool) -> Self {
        self.inner.lock_recover().draft_layers = Some(loads);
        self
    }

    /// Names in use at the moment of a registration that the facts do not show.
    pub(super) fn with_names_taken(self, names: &[&str]) -> Self {
        self.inner.lock_recover().also_taken =
            names.iter().map(|name| (*name).to_owned()).collect();
        self
    }

    /// A registration that is refused, in these words.
    pub(super) fn refusing_registration(self, words: &str) -> Self {
        self.inner.lock_recover().refuse_register = Some(words.to_owned());
        self
    }

    /// The drafts the chain asked to register, in order.
    pub(super) fn registered(&self) -> Vec<ModelDraft> {
        self.inner.lock_recover().registered.clone()
    }

    pub(super) fn on_pause(&self, hook: PauseHook) {
        *self.on_pause.lock_recover() = Some(hook);
    }

    /// Every action the chain queued, in order.
    pub(super) fn queued(&self) -> Vec<ProductAction> {
        self.inner.lock_recover().queued.clone()
    }

    /// The names of the actions the chain queued (`find_install_plan`, `download_model`, …).
    pub(super) fn names(&self) -> Vec<String> {
        self.queued()
            .iter()
            .map(|action| {
                serde_json::to_value(action)
                    .ok()
                    .and_then(|value| value["action"].as_str().map(str::to_owned))
                    .unwrap_or_default()
            })
            .collect()
    }

    /// The jobs the chain asked to stop, in order.
    pub(super) fn cancelled(&self) -> Vec<JobId> {
        self.inner.lock_recover().cancelled.clone()
    }
}

impl SetupDoor for Scripted {
    fn queue(&self, action: ProductAction) -> Result<JobId, SetupError> {
        let mut inner = self.inner.lock_recover();
        inner.queued.push(action);
        let reply = inner
            .replies
            .pop_front()
            .unwrap_or_else(|| Reply::Refuse("the script has no reply for this action".into()));
        let script = match reply {
            Reply::Refuse(words) => return Err(SetupError::Refused { words }),
            Reply::Job(script) => script,
        };
        inner.next += 1;
        let id = format!("scripted-{}", inner.next);
        if let Some(effect) = script.effect {
            effect(&mut inner.facts);
        }
        if !script.gone {
            inner.jobs.insert(
                id.clone(),
                Live {
                    looks: script.looks.into(),
                    last: None,
                    on_cancel: script.on_cancel,
                },
            );
        }
        Ok(id)
    }

    fn register(&self, draft: &ModelDraft) -> Result<String, SetupError> {
        let mut inner = self.inner.lock_recover();
        inner.registered.push(draft.clone());
        let taken = inner
            .facts
            .catalog
            .models
            .iter()
            .map(|model| model.key.clone())
            .chain(inner.also_taken.iter().cloned())
            .collect::<std::collections::HashSet<_>>();
        if let Some(words) = inner.refuse_register.clone() {
            return Err(SetupError::Refused { words });
        }
        // the rule of the service's write: the first free key, never a row replaced
        let key = std::iter::once(draft.key.clone())
            .chain((2_u32..).map(|number| format!("{}-{number}", draft.key)))
            .find(|candidate| !taken.contains(candidate))
            .unwrap_or_else(|| draft.key.clone());
        inner.facts.catalog.models.push(ModelSummary {
            key: key.clone(),
            display_name: draft.display_name.clone(),
            backend: draft.backend.clone(),
            runtime_id: draft.runtime_id.clone(),
            artifact: draft.artifact.display().to_string(),
            model_ref: draft.model_ref.clone(),
            context: draft.context,
            available: true,
            artifact_modified_ms: None,
            file_fault: None,
            fault_detail: None,
            vision: None,
            files: Vec::new(),
            fields: draft.fields.clone(),
        });
        Ok(key)
    }

    fn job(&self, id: &str) -> Option<JobSnapshot> {
        let mut inner = self.inner.lock_recover();
        let live = inner.jobs.get_mut(id)?;
        if live.looks.len() > 1 {
            live.last = live.looks.pop_front();
        } else if let Some(only) = live.looks.front() {
            live.last = Some(only.clone());
        }
        let mut look = live.last.clone()?;
        look.id = id.to_owned();
        Some(look)
    }

    fn cancel(&self, id: &str) {
        let mut inner = self.inner.lock_recover();
        inner.cancelled.push(id.to_owned());
        if let Some(live) = inner.jobs.get_mut(id)
            && let Some(ended) = live.on_cancel.take()
        {
            live.looks = VecDeque::from([*ended]);
        }
    }

    fn facts(&self) -> ProductSnapshot {
        self.inner.lock_recover().facts.clone()
    }

    fn serving(&self) -> Option<String> {
        self.inner.lock_recover().serving.clone()
    }

    fn serving_draft_layers(&self) -> Option<bool> {
        self.inner.lock_recover().draft_layers
    }

    fn pause(&self) {
        let pauses = {
            let mut inner = self.inner.lock_recover();
            inner.pauses += 1;
            inner.pauses
        };
        if let Some(hook) = self.on_pause.lock_recover().as_mut() {
            hook(pauses);
        }
    }
}

// --- the product the door shows ---------------------------------------------------------------

/// The product of the `empty` scenario (a Linux PC with one 32 GiB card, no engine, no model),
/// with its data root in `temp`.
pub(super) fn facts(temp: &TempDir) -> ProductSnapshot {
    let text = std::fs::read_to_string(EMPTY).expect("the empty scenario");
    let scenario: Value = serde_json::from_str(&text).expect("the scenario is JSON");
    let mut facts: ProductSnapshot =
        serde_json::from_value(scenario["product"].clone()).expect("the product snapshot");
    facts.paths = ProductPaths::from_root(temp.join("root"));
    facts.runtimes.clear();
    facts.catalog.models.clear();
    facts.catalog_state = CatalogState::Present;
    // a catalog of schema 2: it takes the typed profile that a place other than the card is written as
    facts.catalog.toml = catalog_text(&[]);
    facts
}

/// The text of a catalog of schema 2 that defines the engines `ids` (a block each).
pub(super) fn catalog_text(ids: &[&str]) -> String {
    ids.iter().fold("schema = 2\n".to_owned(), |text, id| {
        format!("{text}\n[backends.{id}]\nkind = \"llama-cpp\"\n")
    })
}

/// A registered engine.
pub(super) fn runtime(id: &str, version: &str, ownership: RuntimeOwnership) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.to_owned(),
        backend: "llama-cpp".to_owned(),
        label: "llama.cpp".to_owned(),
        version: version.to_owned(),
        program: PathBuf::from(format!("runtimes/{id}/{version}/llama-server")),
        runtime_dir: None,
        ownership,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// An install plan for llama.cpp, as `FindInstallPlan` would answer it.
pub(super) fn plan(version: &str) -> Value {
    json!({
        "id": "llama-cpp",
        "backend": "llama-cpp",
        "label": format!("llama.cpp {version}"),
        "version": version,
        "platform": serde_json::to_value(ProductPlatform::Linux).expect("a platform"),
        "architecture": "x86_64",
        "source": {
            "kind": "archive",
            "url": "https://example.org/llama.tar.gz",
            "sha256": "0".repeat(64),
            "format": "tar_gz",
            "executable": "bin/llama-server"
        },
        "validation_args": ["--version"],
        "known_download_bytes": null,
        "requirements": []
    })
}
