//! How far the one-button setup has got, as it crosses to the window (`JobSnapshot::setup`): three
//! parts, each with a state, and the facts the window words them with. Codes only, never a
//! sentence; `desktop/ui/src/api/pairs.ts` reads them and `desktop/ui/src/api/wire/setup-progress.json`,
//! written by `desktop::pair_setup_wire_tests`, is the proof that the two halves agree.
//!
//! The chain is `setup`'s; this module is its picture. The job that carries it is the driver job of
//! the chain, which also mirrors the stage, the bytes and the words of the part that runs now.

use serde::{Deserialize, Serialize};

/// What the window asks the shell to set up: the pair as it showed it (the candidate's id), the
/// memory (context) and the place. The shell finds the candidate again by its id; nothing else the
/// window knew about the pair is trusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairSetupRequest {
    /// The candidate's id (`pairs/candidates.toml`).
    pub id: String,
    /// The memory (context) in tokens, as the card showed it.
    pub context: u32,
    /// Where the pair runs, as the card showed it.
    pub placement: super::PlacementKind,
}

/// What the window asks the shell to set up from the Hugging Face tab: the repository of a model
/// folder, and the commit the tab listed it at. The shell lists the repository again and refuses a
/// request whose commit has moved; nothing else the window knew about the folder is trusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSetupRequest {
    /// `owner/name`, as the hub names the repository.
    pub repo: String,
    /// The commit of the listing the tab showed (`ModelFolder::revision`), 40 hex digits.
    pub revision: String,
}

/// The progress of one setup: the pair, the part that runs now, the state of each part, and what the
/// chain found out on the way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupProgress {
    /// The candidate's id.
    pub pair: String,
    /// The candidate's label (`Qwen3 8B`), so that the window needs no list to name the model.
    pub label: String,
    /// The part that runs now, or the one the chain stopped at.
    pub now: SetupPart,
    pub engine: PartState,
    pub model: PartState,
    pub start: PartState,
    /// The catalog key of the model once the chain knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_key: Option<String>,
    /// The version of the engine once the chain knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_version: Option<String>,
    /// An optional step of the model's preparation failed (Strata's draft layers): its tool and
    /// its own words, raw. The model is ready without it; the window says so, and that the setup
    /// can be pressed again.
    #[serde(default)]
    pub optional_failed: Option<String>,
    /// The picture reader could not be fetched or switched on: its own words, raw. The model is
    /// ready without it; the window says so, and that "Understand images" on the model's page
    /// tries again.
    #[serde(default)]
    pub vision_failed: Option<String>,
}

/// The three parts, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupPart {
    Engine,
    Model,
    Start,
}

/// Where one part stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PartState {
    Waiting,
    Running,
    Done,
    /// Nothing was needed: the part's work was already done.
    Skipped {
        because: SkipBecause,
    },
    Failed {
        because: FailBecause,
    },
    Cancelled,
}

/// Why a part had nothing to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipBecause {
    /// The engine is registered in a catalog that is there.
    AlreadyInstalled,
    /// A row of the catalog already names this file and the file is there.
    AlreadyHere,
    /// The file was in the models folder, whole, and only its row was added. A model part that
    /// downloaded something is `Done`, not this.
    FoundInModelsFolder,
    /// A model other than this one is running, so this one was not started under the person.
    AnotherModelRuns,
}

/// Why a part failed. The words of the failure are the job's; the window words the cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailBecause {
    /// The engine could not be found, installed or adopted.
    Install,
    /// The model could not be downloaded.
    Download,
    /// The model was downloaded but its row could not be added to the catalog.
    AddRow,
    /// A model file was found in the models folder, whole, but its row could not be added to the catalog.
    AddFound,
    /// The catalog is of the older format, which cannot state where this model runs: stopped before
    /// anything was downloaded.
    OldCatalog,
    /// A file of the name is in the models folder, and it is not this model.
    OtherFileThere,
    /// The downloaded model could not be prepared for its engine.
    Prepare,
    /// The model could not be started.
    Start,
    /// The daemon's memory check stopped the start: a smaller memory (context) helps.
    MemoryCheck,
}

impl SetupProgress {
    /// The progress of a setup that has not begun: every part waits, the engine is next.
    pub(crate) fn begin(pair: &str, label: &str) -> Self {
        Self {
            pair: pair.to_owned(),
            label: label.to_owned(),
            now: SetupPart::Engine,
            engine: PartState::Waiting,
            model: PartState::Waiting,
            start: PartState::Waiting,
            model_key: None,
            engine_version: None,
            optional_failed: None,
            vision_failed: None,
        }
    }

    /// The state of `part`, to read or to change.
    pub(crate) fn part_mut(&mut self, part: SetupPart) -> &mut PartState {
        match part {
            SetupPart::Engine => &mut self.engine,
            SetupPart::Model => &mut self.model,
            SetupPart::Start => &mut self.start,
        }
    }
}
