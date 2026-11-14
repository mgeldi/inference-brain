//! The facts behind the options of the Expert view: which choice of each setting this engine, this
//! build and this model can take, and the things of the model file and this PC the page shows
//! beside them.
//!
//! Start at [`profile_facts`]. It answers, for one row of the catalog, in a document the window
//! reads as it is:
//!
//! - **the options** — every choice of every setting the engine declares a closed set of words
//!   for (the cache types, the speculative methods), each available or locked with a stable word
//!   for why: the engine has no such choice, the active build lacks it (and which other build of
//!   the catalog has it, when one is read to), or the library cannot tell (the files of the active
//!   build do not say whether it has what the choice needs: "cannot tell", never "available").
//!   The sets come from the engine's own declaration — `EngineSpec::kv_types`, the words of a
//!   knob, the build features a value needs (`KnobDecl::value_needs`) read off the installed
//!   engine — so a new engine or a new cache type needs no line here;
//! - **the model file** — the layers, whether the weights carry an MTP head (the metadata and
//!   the tensor names are read, bounded), whether the file's chat template asks the model to think
//!   (the same bounded read: a template past its bound, or no template at all, is **unknown** and
//!   never "does not think"), and the projector file with its size;
//! - **this PC** — the named sampling sets of the model's family, and whether a draft model is
//!   there. A draft model must share the tokenizer of the main one, and the bounded reader keeps
//!   no vocabulary to compare, so the library says **unknown** whenever another model of the
//!   catalog could be one, and "no draft model" only when none is smaller than this one.
//!
//! What cannot be read is `None` or `unknown`, never "missing": a file that is not there, a
//! program the rules cannot read. The call writes nothing and starts no process (the build's rules
//! that would run the program stay unknown), and it reads the files of the engine's installation
//! (the program and the libraries beside it), so it belongs on a thread that may wait.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::preview::{self, PreviewError};
use crate::backend_kind::engine::{EngineBuild, EngineSpec};
use crate::backend_kind::features::{Feature, FeatureState};
use crate::backend_kind::knobs::{Knob, KnobDecl, ValueRule};
use crate::backends::builds;
use crate::config::{BackendRuntime, Config, ModelConfig};
use crate::launch::plan::LaunchPlan;
use crate::launch::resolve::profile_name;
use crate::launcher::plan::file_facts::gguf_artifact;
use crate::model_file::gguf::{self, GgufFacts, Want};
use crate::runtime_modes::{overlay, runtime_mode_profile};

/// Why one choice of a setting cannot be taken, by a stable word the window words itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum OptionLock {
    /// The active build of the engine lacks it. `build` is the id of another runtime of the
    /// catalog, of the same engine, whose files say it has it; `None` when no other build is
    /// known to.
    NeedsBuild { build: Option<String> },
    /// No small model that could draft for this one is on this PC.
    NoDraftModel,
    /// The engine has no such choice.
    Unsupported,
    /// The library cannot tell: the files that decide it cannot be compared or read.
    Unknown,
}

/// One choice of one setting, as the Expert view offers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionFact {
    /// The setting, as the typed profile names it (`kv.k`, `speculative.mode`).
    pub field: String,
    /// The choice, in the profile's word (`q8_0`, `mtp`).
    pub value: String,
    /// Why it cannot be taken, or `None` when it can.
    pub lock: Option<OptionLock>,
}

/// A named set of sampling values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SamplingSetFact {
    /// The name the catalog stores in `sampling.preset`.
    pub id: String,
    /// What the set stands for.
    pub label: String,
    /// The values it states, by the name of the sampling field.
    pub values: Vec<SamplingValue>,
}

/// One value a sampling set states.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SamplingValue {
    pub name: String,
    pub value: String,
}

/// The vision projector the launch names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectorFact {
    /// The file name of the projector.
    pub file: String,
    /// Its size in whole MiB; `None` when the file is not there or the launch names it relative.
    pub size_mib: Option<u64>,
}

/// Everything the Expert view reads about the row's file, its engine build and this PC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileFacts {
    /// The key of the row.
    pub model: String,
    /// The layers of the model; `None` when the file was not read.
    pub layers: Option<u64>,
    /// Every choice of a setting with a closed set of words, available or locked.
    pub options: Vec<OptionFact>,
    /// Why draft-model decoding cannot be chosen; `None` when it can.
    pub draft_model: Option<OptionLock>,
    /// Whether the weights carry an MTP head; `None` when the file said nothing either way.
    pub mtp_head: Option<bool>,
    /// Whether the start loads draft layers of their own (Strata's `--mtp` folder), which the
    /// launch keeps only while the folder is complete (`backends::strata_mtp`): what the page says
    /// of look-ahead follows the line the model starts with.
    #[serde(default)]
    pub draft_layers: bool,
    /// Whether the model thinks before answering, as the chat template of its file says; `None`
    /// when no template could be read (the file states none, states one of another shape, is not
    /// text, or is past the reader's bound). Unknown is never "does not think".
    pub thinks: Option<bool>,
    /// The named sampling sets of the model's family, empty for a model with none.
    pub sampling_sets: Vec<SamplingSetFact>,
    /// The projector the launch names, if any.
    pub projector: Option<ProjectorFact>,
}

/// The facts of the row `model_key` of the catalog at `catalog`.
///
/// # Errors
///
/// [`PreviewError::Catalog`] for a catalog that cannot be read, [`PreviewError::UnknownModel`] for
/// a key it lacks, and [`PreviewError::Launch`] for a row whose launch does not resolve.
pub fn profile_facts(catalog: &Path, model_key: &str) -> Result<ProfileFacts, PreviewError> {
    let config = Config::load(catalog).map_err(|error| preview::catalog_failure(catalog, error))?;
    let row = config
        .resolve_model(model_key)
        .map_err(|_| PreviewError::UnknownModel {
            model: model_key.to_owned(),
        })?;
    let plan = preview::preview_plan(&config, row)?;
    let file = read_file(&plan);
    let builds = Builds::of(&config, row);
    Ok(ProfileFacts {
        model: row.key.clone(),
        layers: file.as_ref().and_then(|facts| facts.block_count),
        options: options(row.backend_kind().spec(), &builds),
        draft_model: draft_model(&config, row, &plan),
        mtp_head: file.as_ref().and_then(GgufFacts::has_mtp_head),
        draft_layers: !matches!(
            crate::launcher::fit::draft::draft_head_bytes(&plan),
            crate::launcher::fit::draft::DraftHead::Absent
        ),
        thinks: file.as_ref().and_then(GgufFacts::thinks),
        sampling_sets: sampling_sets(row),
        projector: projector(&plan),
    })
}

/// The metadata and tensor names of the GGUF the launch names, `None` for a launch that names no
/// readable one.
fn read_file(plan: &LaunchPlan) -> Option<GgufFacts> {
    gguf::read(&gguf_artifact(plan)?, Want::TensorNames).ok()
}

// --- the engine build ----------------------------------------------------------------------------

/// What the builds of the catalog's runtimes can do, read when a choice asks for it and once per
/// runtime: the active one of the row, and the others of its engine only when the active build
/// lacks what a choice needs.
struct Builds<'a> {
    spec: &'static EngineSpec,
    /// The id of the runtime the row runs on.
    active: &'a str,
    runtimes: Vec<(&'a String, &'a BackendRuntime)>,
    read: std::cell::RefCell<BTreeMap<String, EngineBuild>>,
}

impl<'a> Builds<'a> {
    fn of(config: &'a Config, row: &'a ModelConfig) -> Self {
        let spec = row.backend_kind().spec();
        let mut runtimes: Vec<_> = config
            .backends
            .iter()
            .filter(|(_, runtime)| runtime.kind == row.backend_kind())
            .collect();
        runtimes.sort_by_key(|(id, _)| id.as_str());
        Self {
            spec,
            active: row.backend_runtime.as_str(),
            runtimes,
            read: std::cell::RefCell::default(),
        }
    }

    /// What the files of the runtime `id` say of `feature`.
    fn state(&self, id: &str, feature: Feature) -> FeatureState {
        let Some((_, runtime)) = self.runtimes.iter().find(|(known, _)| known.as_str() == id)
        else {
            return FeatureState::Unknown;
        };
        let mut read = self.read.borrow_mut();
        read.entry(id.to_owned())
            .or_insert_with(|| builds::read_files(self.spec, runtime))
            .features
            .state(feature)
    }

    /// The first other runtime of the engine, by id, whose build has `feature`.
    fn other_with(&self, feature: Feature) -> Option<String> {
        self.runtimes
            .iter()
            .map(|(id, _)| id.as_str())
            .filter(|id| *id != self.active)
            .find(|id| self.state(id, feature) == FeatureState::Present)
            .map(str::to_owned)
    }

    /// The lock `feature` puts on a choice: a build whose files **say** it lacks the feature locks
    /// it ([`OptionLock::NeedsBuild`]), and a build whose files cannot say (the program moved, a
    /// layout the rule does not know, a runtime the catalog lacks) makes the choice
    /// [`OptionLock::Unknown`], never "available": an input that cannot be read gives "cannot tell",
    /// not a guess. A build that has the feature locks nothing.
    fn lock(&self, feature: Feature) -> Option<OptionLock> {
        match self.state(self.active, feature) {
            FeatureState::Present => None,
            FeatureState::Absent => Some(OptionLock::NeedsBuild {
                build: self.other_with(feature),
            }),
            FeatureState::Unknown => Some(OptionLock::Unknown),
        }
    }
}

// --- the options ---------------------------------------------------------------------------------

/// The choices a field offers. The cache offers the engine's cache types (its own table, else the
/// words of its closed value rule). Any other field offers the profile's words that it spells
/// differently on the engine (`mtp` for `draft-mtp`, `fit` for `on`): those are its choices, and
/// the many spellings a value rule also takes (`true`, `enabled`, `1`) are not. A field of free
/// values (a count, a path) offers none.
fn choices(spec: &EngineSpec, decl: &KnobDecl) -> Vec<&'static str> {
    match decl.value {
        _ if decl.knob == Knob::Kv && !spec.kv_types.is_empty() => {
            spec.kv_types.iter().map(|kind| kind.name).collect()
        }
        ValueRule::OneOf(words) if decl.knob == Knob::Kv => words.to_vec(),
        _ => decl.words.iter().map(|(profile, _)| *profile).collect(),
    }
}

/// Whether the engine takes the word `engine` on the field, by its value rule: a closed set admits
/// its words only, and an empty word says the option is left out, which every engine can do.
fn admits(decl: &KnobDecl, engine: &str) -> bool {
    match decl.value {
        ValueRule::OneOf(words) => engine.is_empty() || words.contains(&engine),
        _ => true,
    }
}

/// The lock on the choice `word` of `decl`, from the engine's declaration and the active build.
fn lock_of(decl: &KnobDecl, word: &str, builds: &Builds<'_>) -> Option<OptionLock> {
    let engine = decl.engine_word(word);
    if decl.unspellable.contains(&word) || !admits(decl, engine) {
        return Some(OptionLock::Unsupported);
    }
    // A feature the build lacks is a verdict and outranks one it cannot tell of.
    let mut cannot_tell = None;
    for lock in decl
        .needs_for(engine)
        .filter_map(|feature| builds.lock(feature))
    {
        if matches!(lock, OptionLock::NeedsBuild { .. }) {
            return Some(lock);
        }
        cannot_tell = Some(lock);
    }
    cannot_tell
}

/// Every choice of every setting the engine declares a closed set of words for.
fn options(spec: &EngineSpec, builds: &Builds<'_>) -> Vec<OptionFact> {
    let mut found: Vec<OptionFact> = Vec::new();
    for decl in spec.knobs {
        let Some(field) = profile_name(decl.knob, decl.field) else {
            continue;
        };
        for word in choices(spec, decl) {
            let seen = found
                .iter()
                .any(|fact| fact.field == field && fact.value == word);
            if !seen {
                found.push(OptionFact {
                    field: field.to_owned(),
                    value: word.to_owned(),
                    lock: lock_of(decl, word, builds),
                });
            }
        }
    }
    found
}

// --- this PC -------------------------------------------------------------------------------------

/// Why draft-model decoding cannot be chosen, `None` when the launch already names a draft model.
/// The other models of the catalog on this PC that are smaller than this one are the candidates;
/// whether one shares the tokenizer is not something the bounded reader can say, so any candidate
/// makes the answer unknown, and no candidate is a definite "none".
fn draft_model(config: &Config, row: &ModelConfig, plan: &LaunchPlan) -> Option<OptionLock> {
    if plan
        .command_states(Knob::Speculative, "draft_model")
        .is_some()
    {
        return None;
    }
    let size = |model: &ModelConfig| {
        let path = config.settings.model_dir.join(&model.file);
        gguf::named_gguf(&path)
            .then(|| std::fs::metadata(&path).ok().map(|meta| meta.len()))
            .flatten()
    };
    let own = size(row);
    let candidate = config
        .models
        .iter()
        .filter(|model| model.key != row.key)
        .filter_map(size)
        .any(|bytes| own.is_none_or(|own| bytes < own));
    Some(if candidate {
        OptionLock::Unknown
    } else {
        OptionLock::NoDraftModel
    })
}

/// The sampling sets of the model's runtime-mode profile; none for a model that has no profile.
fn sampling_sets(row: &ModelConfig) -> Vec<SamplingSetFact> {
    let Some(profile) = runtime_mode_profile(row) else {
        return Vec::new();
    };
    overlay::sampling_sets(profile)
        .into_iter()
        .map(|set| SamplingSetFact {
            label: set.name.clone(),
            id: set.name,
            values: set
                .values
                .into_iter()
                .map(|(name, value)| SamplingValue {
                    name: name.to_owned(),
                    value,
                })
                .collect(),
        })
        .collect()
}

/// The projector the launch names, whichever side of the card it is on.
fn projector(plan: &LaunchPlan) -> Option<ProjectorFact> {
    let path = PathBuf::from(plan.command_states(Knob::Vision, "projector")?);
    let file = path.file_name()?.to_string_lossy().into_owned();
    let size_mib = path
        .is_absolute()
        .then(|| std::fs::metadata(&path).ok())
        .flatten()
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len() / (1024 * 1024));
    Some(ProjectorFact { file, size_mib })
}
