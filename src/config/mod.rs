//! The catalog as the rest of the crate sees it: `Config` with its `Settings`, backend runtimes,
//! presets and models (`ModelConfig`), and `parse_config`, which reads the committed catalog text
//! (`inference-brain.models.toml`) into it. A file that starts with `schema = 2` may give a row a
//! typed `[models.profile]` (`schema_v2`); a file without `schema` reads as it always did.
//!
//! `parse_config` works in three stages: the raw rows as written, the migration of the legacy
//! runtime settings into `[backends]` entries, and the checks that need the whole catalog
//! (`validate_config`: runtimes, model identities, pre-start hooks, the default, fallback and
//! approval models, the two preset names). Machine-specific paths are not here: `host_config`
//! applies the local overlay and the environment and holds `Config::load`, the usual entry point.
//!
//! `Config` also answers what the rest of the crate asks of a catalog. `resolve_model` takes a
//! stable key first, then an alias, a `model_ref` or a file name, refuses an ambiguous match,
//! and refuses a served model id several rows share: that name is a family, not a model
//! (R-M3-59) — unless one of the family's rows aliases it, in which case it resolves to that
//! row, the family's preferred member (R-M3-59b).
//! `prompt_cache_enabled` needs the setting, the model's consent and a backend that can save slot
//! state.

pub(crate) use gateway::{DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE, GatewayAuth, GatewayRouting};
pub(crate) use performance_hold::HoldPolicy;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::backend_kind::BackendKind;
use crate::units::Port;

mod archive;
#[cfg(test)]
mod archive_tests;
mod error;
mod gateway;
mod host_settings;
pub(crate) mod migrate;
mod performance_hold;
pub(crate) mod pre_start_hook;
mod prompt_cache_settings;
mod roles;
mod runtime_mode_profile;
pub(crate) mod schema_v2;
pub(crate) mod text;
pub(crate) mod user_catalog;

use archive::validate_archived_settings;
pub(crate) use archive::{ModelArchive, ModelSource};
pub(crate) use error::ConfigError;
pub(crate) use host_settings::HostSettings;
pub(crate) use pre_start_hook::PreStartHook;
pub(crate) use prompt_cache_settings::PromptCacheSettings;
pub(crate) use roles::Role;
use roles::{RawRole, build_roles};
pub(crate) use runtime_mode_profile::{
    BuiltInProfile, DeclaredProfile, ModeHistory, ModeReasoning, ModeRow, RawProfile,
    RuntimeModeProfile, build_mode_profiles,
};
// The words a catalog row may name: the tests of `runtime_modes` check them against its mode names.
#[cfg(test)]
pub(crate) use runtime_mode_profile::DATA_MODE_WORDS;
pub(crate) use schema_v2::Profile;

/// What the supervisor does when the model server exits without being asked to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecoveryPolicy {
    /// The model stays off; the owner decides what runs next.
    #[default]
    StayStopped,
    /// Boot the fallback after an unexpected exit (the original behaviour).
    Fallback,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    pub default_model: String,
    pub fallback_model: Option<String>,
    pub readiness_timeout_ms: Option<u64>,
    pub default_preset: String,
    pub default_port: Port,
    pub approval_model: Option<String>,
    pub approval_preset: String,
    pub approval_port: Port,
    pub model_dir: PathBuf,
    /// Preserve a llama.cpp slot's KV state across a model switch.
    pub prompt_cache: bool,
    /// Defaults to a temporary directory; cache snapshots can be large.
    pub prompt_cache_dir: PathBuf,
    pub prompt_cache_timeout_ms: u64,
    pub prompt_cache_max_entries: usize,
    pub prompt_cache_max_bytes: u64,
    /// Capture one qualified Strata parent in tmpfs, then write it behind worker startup.
    pub prompt_cache_writeback: bool,
    pub prompt_cache_stage_dir: PathBuf,
    /// The largest request body, in MiB, that the public inference port reads. A larger one is
    /// refused with a 413; the gateway's total for all bodies in flight caps it from above.
    pub gateway_max_body_mib: u64,
    /// The dwell of the routed switch, in seconds: a model that became ready less than this
    /// ago and is not idle is not switched away by a request naming another model. `0` means
    /// no dwell: an endpoint that is quiet under its fence switches.
    pub gateway_switch_dwell_secs: u64,
    /// `[settings].gateway_auth`: how the public inference port guards itself (T-043). `token`
    /// (the default) demands the bearer token from every peer, loopback included (R-8); `off`
    /// is honoured for a loopback bind only — a non-loopback bind without a token is not
    /// published (D-003).
    pub gateway_auth: GatewayAuth,
    /// `[settings].gateway_routing`: what a request that names a model other than the one that
    /// runs does. `route` (the default) switches to it; `fixed` answers 409 `model_not_served`
    /// and starts and stops nothing; `loaded` serves the model that runs under any name and
    /// starts and stops nothing. It is read when the daemon starts.
    pub gateway_routing: GatewayRouting,
    /// `[settings].gateway_allowed_hosts`: the names a `Host` (or an `Origin`, R-M3-39) may
    /// carry beside the bound host, the loopback names and the `host:port` form. Empty by
    /// default: the port answers to its own address and nothing else.
    pub gateway_allowed_hosts: Vec<String>,
    /// `[settings].gateway_switch_max_per_minute` (R-M3-38): the routed switches this gateway
    /// may start in a minute; `0` is no limit. A request that would start one beyond it is
    /// refused 503 `switch_rate_limited` with a `Retry-After`.
    pub gateway_switch_max_per_minute: u64,
    /// `[settings].gateway_switch_deadline_secs` (R-M3-50): how long the routed switch's **host
    /// call** may stand — the lifecycle step on the blocking thread, armed **beside the call**
    /// (R-M3-57), from the moment it is handed to that thread to the answer. Past it the requests
    /// that wait get 503 `model_switching` with `Retry-After: 30`, the deadline is recorded in the
    /// event log at error (once per call, ungated), and the fence stays with the call
    /// that owns it until the host returns. `0` is refused at the load: a switch asked of the
    /// host is never instantaneous.
    pub gateway_switch_deadline_secs: u64,
    pub recovery_on_unexpected_exit: RecoveryPolicy,
    /// `[settings].performance_hold`: what a power-profile hold that cannot be taken means for a
    /// start. `best_effort` (the default) starts the model without it and says so once;
    /// `required` refuses the start.
    pub performance_hold: HoldPolicy,
    /// `[settings].load_last_model`: an idle daemon (`ib daemon --idle`, which is how the desktop
    /// app and the tray start it) loads the model the last run served as soon as it is up, instead
    /// of waiting for a request. Off by default. Nothing is loaded when no model is remembered or
    /// the remembered one is not in the catalog any more. It is read when the daemon starts.
    pub load_last_model: bool,
    /// Loopback tenants told to release the GPU before primary model (re)starts.
    /// Approval sidecars do not invoke these hooks.
    pub pre_start_hooks: Vec<PreStartHook>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackendRuntime {
    pub kind: BackendKind,
    pub program: PathBuf,
    /// Runtime checkout, separate from an interpreter or launcher executable.
    pub runtime_dir: Option<PathBuf>,
    pub(crate) program_origin: BackendProgramOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BackendProgramOrigin {
    Declared,
    LegacyImplicitCommand,
}

impl BackendRuntime {
    pub(crate) fn declared(kind: BackendKind, program: PathBuf) -> Self {
        Self {
            kind,
            program,
            runtime_dir: None,
            program_origin: BackendProgramOrigin::Declared,
        }
    }

    fn legacy_implicit_command(kind: BackendKind, program: PathBuf) -> Self {
        Self {
            kind,
            program,
            runtime_dir: None,
            program_origin: BackendProgramOrigin::LegacyImplicitCommand,
        }
    }

    pub(crate) fn replace_with_declared_program(&mut self, program: PathBuf) {
        self.program = program;
        self.program_origin = BackendProgramOrigin::Declared;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelConfig {
    pub key: String,
    pub display_name: String,
    pub file: String,
    pub model_ref: Option<String>,
    pub mmproj: Option<String>,
    pub alias: String,
    pub served_model_id: Option<String>,
    pub purpose: String,
    pub context: u32,
    pub quant: String,
    pub kv: String,
    pub backend: String,
    pub hint: String,
    pub traits: Vec<String>,
    pub capabilities: Vec<String>,
    pub routing_status: String,
    pub preferred_roles: Vec<String>,
    pub task_horizons: Vec<String>,
    pub architecture: String,
    pub active_parameters_b: Option<u32>,
    pub speed_tier: String,
    pub env: Vec<(String, String)>,
    /// `None` inherits `[settings].prompt_cache`.
    pub prompt_cache: Option<bool>,
    pub readiness_timeout_ms: Option<u64>,
    pub runtime_mode_profile: Option<RuntimeModeProfile>,
    pub args: Vec<String>,
    pub backend_runtime: String,
    pub(crate) backend_kind: BackendKind,
    /// The typed knobs of a schema 2 row; `None` for a row without a `[models.profile]` table.
    pub(crate) profile: Option<Profile>,
    /// `[models.source]`: the origin a download recorded, and the origin the archive of this row
    /// confirmed. `None` for a row with no recorded origin.
    pub(crate) source: Option<ModelSource>,
    /// `[models.archive]`: the row's archived state. Its presence **is** the state; a row that
    /// keeps its weights has `None`.
    pub(crate) archive: Option<ModelArchive>,
}

impl ModelConfig {
    pub(crate) fn backend_kind(&self) -> BackendKind {
        self.backend_kind
    }

    /// Whether this row is archived: its card is kept and its data was deleted, so the row names no
    /// launch. The presence of the table is the whole state.
    pub(crate) fn is_archived(&self) -> bool {
        self.archive.is_some()
    }

    pub(crate) fn mmproj_path(&self, model_dir: &Path) -> Option<PathBuf> {
        self.mmproj.as_ref().map(|path| model_dir.join(path))
    }

    /// The downloaded copy of a row whose engine could fetch its hub id itself (vLLM): its `file`
    /// under `model_dir`, when `model_ref` is a hub id and that file or folder is there. A pair set
    /// up by button records its repository as `model_ref` and downloads it into the models folder;
    /// the row then runs from the copy, and its artifact is local. `None` otherwise.
    pub(crate) fn hub_copy(&self, model_dir: &Path) -> Option<PathBuf> {
        let capabilities = self.backend_kind.capabilities();
        if self.file.trim().is_empty()
            || capabilities.requires_local_artifact(self.model_ref.as_deref())
        {
            return None;
        }
        let path = model_dir.join(&self.file);
        (path.is_file() || path.is_dir()).then_some(path)
    }

    /// The row's local artifact, its `file` under `model_dir`: for an engine that needs one, and
    /// for a hub id with its downloaded copy (`hub_copy`). `None` for a model the engine fetches.
    pub(crate) fn local_artifact(&self, model_dir: &Path) -> Option<PathBuf> {
        self.backend_kind
            .capabilities()
            .requires_local_artifact(self.model_ref.as_deref())
            .then(|| model_dir.join(&self.file))
            .or_else(|| self.hub_copy(model_dir))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Config {
    pub settings: Settings,
    pub backends: BTreeMap<String, BackendRuntime>,
    pub presets: BTreeMap<String, Vec<String>>,
    /// The runtime mode profiles this catalog declares as data, by name (`runtime_mode_profile`).
    /// The built-in tables are not in it; a row's name resolves against it and them (T-096).
    pub runtime_mode_profiles: BTreeMap<String, Arc<DeclaredProfile>>,
    pub models: Vec<ModelConfig>,
    /// Role name to model and mode (`roles`); empty unless a catalog file has a `[roles]` table.
    pub(crate) roles: BTreeMap<String, Role>,
    /// What belongs to this machine: set by the local overlay, never by the catalog.
    pub(crate) host: HostSettings,
    pub(crate) local_config_path: Option<PathBuf>,
    pub(crate) local_config_loaded: bool,
    /// Where the user catalog is looked for (`host_config`), whether or not a file is there;
    /// `None` when the environment names no configuration directory.
    pub(crate) user_catalog_path: Option<PathBuf>,
}

/// The aliases of a row, as the catalog reads them: comma-separated, trimmed, the empty ones
/// dropped. Every reader of a name — `/switch`, the model list, the routing view of the public
/// port, and the check that a name belongs to one model — splits the field this way, so a name is
/// the same name in all of them.
pub(crate) fn alias_names(alias: &str) -> impl Iterator<Item = &str> {
    alias
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

impl Config {
    /// Prompt-cache preservation needs both a backend that can save slot state
    /// and consent from settings and the model row.
    pub(crate) fn prompt_cache_enabled(&self, model: &ModelConfig) -> bool {
        self.settings.prompt_cache
            && model.prompt_cache.unwrap_or(true)
            && model.backend_kind().capabilities().prompt_cache
    }

    pub(crate) fn prompt_cache_settings(&self) -> PromptCacheSettings {
        PromptCacheSettings {
            enabled: self.settings.prompt_cache,
            dir: self.settings.prompt_cache_dir.clone(),
            timeout: std::time::Duration::from_millis(self.settings.prompt_cache_timeout_ms),
            max_entries: self.settings.prompt_cache_max_entries,
            max_bytes: self.settings.prompt_cache_max_bytes,
        }
    }

    pub(crate) fn model(&self, requested: &str) -> Option<&ModelConfig> {
        self.resolve_model(requested).ok()
    }

    /// Stable keys take precedence over human aliases and artifact shortcuts. A served model id
    /// **shared** by several rows names no single model (R-M3-59): the CLI and the control
    /// socket, `ib switch <name>`, are refused with the id and the number of rows named — unless
    /// one of the family's rows aliases the id, in which case the name is the alias of that row
    /// and resolves to it, the family's preferred member (R-M3-59b).
    pub(crate) fn resolve_model(&self, requested: &str) -> Result<&ModelConfig, ConfigError> {
        if let Some(model) = self.models.iter().find(|model| model.key == requested) {
            return Ok(model);
        }
        if let Some(rows) = self.shared_served_id(requested) {
            return match self.preferred_member(requested) {
                Some(member) => Ok(member),
                None => Err(ConfigError::SharedServedModelId {
                    id: requested.to_owned(),
                    rows,
                }),
            };
        }
        let base = requested.rsplit('/').next().unwrap_or(requested);
        let stem = base.strip_suffix(".gguf").unwrap_or(base);
        let candidates = self
            .models
            .iter()
            .filter(|model| {
                alias_names(&model.alias).any(|alias| alias == requested)
                    || model.model_ref.as_deref() == Some(requested)
                    || requested == model.file
                    || {
                        let filename = model.file.rsplit('/').next().unwrap_or(&model.file);
                        !base.is_empty()
                            && (base == filename
                                || stem == filename.strip_suffix(".gguf").unwrap_or(filename))
                    }
            })
            .collect::<Vec<_>>();
        match candidates.as_slice() {
            [model] => Ok(model),
            [] => Err(ConfigError::UnknownModel {
                requested: requested.to_owned(),
            }),
            _ => Err(ConfigError::AmbiguousModel {
                requested: requested.to_owned(),
                candidates: candidates.iter().map(|model| model.key.clone()).collect(),
            }),
        }
    }

    /// The number of rows reporting under the served model id `id`, when **several** carry it:
    /// the family name of R-M3-59. An id one row carries is not a family, and a name no row
    /// carries is not a name.
    pub(crate) fn shared_served_id(&self, id: &str) -> Option<usize> {
        self.shared_served_ids()
            .into_iter()
            .find(|(name, _)| *name == id)
            .map(|(_, rows)| rows)
    }

    /// Every served model id carried by **more than one** row, with the number of rows that
    /// carry it, in name order: the catalog's families (R-M3-59). The doctor notes each.
    pub(crate) fn shared_served_ids(&self) -> Vec<(&str, usize)> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for model in &self.models {
            if let Some(id) = model_served_name(model) {
                *counts.entry(id).or_default() += 1;
            }
        }
        counts.into_iter().filter(|(_, rows)| *rows > 1).collect()
    }

    /// The member a family's shared id `id` **names** (R-M3-59b): the row that reports under
    /// the id and carries it as one of its aliases — the alias of the shared id names the
    /// family's preferred member. Validation keeps at most one such row, so the answer of a
    /// valid catalog does not depend on the row order; `None` when no row aliases the id.
    pub(crate) fn preferred_member(&self, id: &str) -> Option<&ModelConfig> {
        self.models.iter().find(|model| {
            model_served_name(model).is_some_and(|served| served == id)
                && alias_names(&model.alias).any(|alias| alias == id)
        })
    }

    pub(crate) fn default_model(&self) -> Result<&ModelConfig, ConfigError> {
        self.resolve_model(&self.settings.default_model)
            .map_err(|error| ConfigError::DefaultModel {
                model: self.settings.default_model.clone(),
                source: Box::new(error),
            })
    }

    pub(crate) fn fallback_model_key(&self) -> &str {
        self.settings
            .fallback_model
            .as_deref()
            .unwrap_or(&self.settings.default_model)
    }

    pub(crate) fn fallback_model(&self) -> Result<&ModelConfig, ConfigError> {
        self.resolve_model(self.fallback_model_key())
            .map_err(|error| ConfigError::FallbackModel {
                source: Box::new(error),
            })
    }

    pub(crate) fn readiness_timeout(&self, model: &ModelConfig, default: Duration) -> Duration {
        model
            .readiness_timeout_ms
            .or(self.settings.readiness_timeout_ms)
            .map(Duration::from_millis)
            .unwrap_or(default)
    }

    pub(crate) fn approval_model(&self) -> Result<Option<&ModelConfig>, ConfigError> {
        let Some(model) = self.settings.approval_model.as_deref() else {
            return Ok(None);
        };
        self.resolve_model(model)
            .map(Some)
            .map_err(|error| ConfigError::ApprovalModel {
                model: model.to_owned(),
                source: Box::new(error),
            })
    }

    pub(crate) fn backend_runtime(
        &self,
        model: &ModelConfig,
    ) -> Result<&BackendRuntime, ConfigError> {
        self.backends.get(&model.backend_runtime).ok_or_else(|| {
            ConfigError::MissingBackendRuntime {
                model: model.key.clone(),
                runtime: model.backend_runtime.clone(),
            }
        })
    }

    pub(crate) fn backend_program(&self, model: &ModelConfig) -> Result<PathBuf, ConfigError> {
        Ok(self.backend_runtime(model)?.program.clone())
    }

    pub(crate) fn missing_mmproj_files(&self) -> Vec<(String, PathBuf)> {
        self.models
            .iter()
            // An archived row's projector went with its weights: the card is a reference, and the
            // absence is the state the archive wrote, never a problem to diagnose.
            .filter(|model| !model.is_archived())
            .filter_map(|model| {
                let path = model.mmproj_path(&self.settings.model_dir)?;
                (!path.is_file()).then(|| (model.key.clone(), path))
            })
            .collect()
    }
}

const DEFAULT_APPROVAL_PORT: u16 = 8091;
const DEFAULT_PROMPT_CACHE_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_PROMPT_CACHE_MAX_ENTRIES: usize = 4;
const DEFAULT_PROMPT_CACHE_MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;
/// The largest request body, in MiB, that the public inference port reads unless
/// `[settings].gateway_max_body_mib` says otherwise.
pub(crate) const DEFAULT_GATEWAY_MAX_BODY_MIB: u64 = 64;
/// The dwell of the routed switch, in seconds, unless
/// `[settings].gateway_switch_dwell_secs` says otherwise. A model that just became ready is
/// worth keeping: the switch that follows it within half a minute is the ping-pong the
/// throughput limit of `docs/operation.md` is about. `0` is no dwell.
pub(crate) const DEFAULT_GATEWAY_SWITCH_DWELL_SECS: u64 = 30;
/// How long the routed switch's host call may stand, in seconds, unless
/// `[settings].gateway_switch_deadline_secs` says otherwise. A real switch stops one launch
/// and starts another on this card, so minutes are the shape of it; a call that runs **past**
/// this is the one that stopped answering, and the requests that wait for it are refused and
/// told to ask again, while the call keeps its fence (R-M3-50).
pub(crate) const DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS: u64 = 600;

fn default_prompt_cache_dir() -> PathBuf {
    #[cfg(unix)]
    {
        crate::platform::paths::default_slot_cache_dir()
    }
    #[cfg(windows)]
    {
        windows_app_data().join("cache").join("slot-cache")
    }
}

fn default_prompt_cache_stage_dir() -> PathBuf {
    #[cfg(unix)]
    {
        crate::platform::paths::default_cache_staging_dir()
    }
    #[cfg(windows)]
    {
        windows_app_data().join("cache").join("staging")
    }
}

#[cfg(windows)]
fn windows_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("InferenceBrain")
}

fn default_routing_status() -> String {
    "manual".to_string()
}

fn default_speed_tier() -> String {
    "unknown".to_string()
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    /// The catalog's schema version; absent in a v1 file (`schema_v2`).
    schema: Option<u32>,
    settings: RawSettings,
    #[serde(default)]
    backends: BTreeMap<String, RawBackendRuntime>,
    #[serde(default)]
    presets: BTreeMap<String, RawPreset>,
    #[serde(default)]
    runtime_mode_profiles: BTreeMap<String, RawProfile>,
    #[serde(default)]
    models: Vec<RawModel>,
    #[serde(default)]
    roles: BTreeMap<String, RawRole>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSettings {
    default_model: String,
    fallback_model: Option<String>,
    readiness_timeout_ms: Option<u64>,
    default_preset: String,
    default_port: Port,
    approval_model: Option<String>,
    approval_preset: Option<String>,
    approval_port: Option<Port>,
    llama_cpp_dir: Option<PathBuf>,
    vllm_bin: Option<PathBuf>,
    ninfer_bin: Option<PathBuf>,
    model_dir: PathBuf,
    prompt_cache: Option<bool>,
    prompt_cache_dir: Option<PathBuf>,
    prompt_cache_timeout_ms: Option<u64>,
    prompt_cache_max_entries: Option<usize>,
    prompt_cache_max_bytes: Option<u64>,
    prompt_cache_writeback: Option<bool>,
    prompt_cache_stage_dir: Option<PathBuf>,
    gateway_max_body_mib: Option<u64>,
    gateway_switch_dwell_secs: Option<u64>,
    gateway_auth: Option<String>,
    gateway_routing: Option<String>,
    gateway_allowed_hosts: Option<Vec<String>>,
    gateway_switch_max_per_minute: Option<u64>,
    gateway_switch_deadline_secs: Option<u64>,
    #[serde(default)]
    recovery_on_unexpected_exit: RecoveryPolicy,
    #[serde(default)]
    performance_hold: HoldPolicy,
    load_last_model: Option<bool>,
    #[serde(default)]
    pre_start_hooks: Vec<RawPreStartHook>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPreStartHook {
    name: String,
    url: String,
    timeout_ms: Option<u64>,
    #[serde(default)]
    skip_models: Vec<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBackendRuntime {
    kind: BackendKind,
    program: PathBuf,
    runtime_dir: Option<PathBuf>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPreset {
    args: Vec<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModel {
    key: String,
    #[serde(default)]
    display_name: String,
    file: String,
    model_ref: Option<String>,
    llama_cpp_dir: Option<PathBuf>,
    mmproj: Option<String>,
    alias: String,
    served_model_id: Option<String>,
    purpose: String,
    /// Required in a v1 file; a schema 2 row may state `context_per_slot` instead.
    context: Option<u32>,
    quant: String,
    kv: String,
    backend: String,
    backend_kind: Option<BackendKind>,
    backend_runtime: Option<String>,
    hint: String,
    #[serde(default)]
    traits: Vec<String>,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default = "default_routing_status")]
    routing_status: String,
    #[serde(default)]
    preferred_roles: Vec<String>,
    #[serde(default)]
    task_horizons: Vec<String>,
    #[serde(default)]
    architecture: String,
    #[serde(default)]
    active_parameters_b: Option<u32>,
    #[serde(default = "default_speed_tier")]
    speed_tier: String,
    #[serde(default)]
    env: Vec<String>,
    prompt_cache: Option<bool>,
    readiness_timeout_ms: Option<u64>,
    /// The profile's **name**, as written: the built-ins plus the catalog's `[runtime_mode_profiles]`
    /// tables answer it, and the catalog that holds the row resolves it (`RuntimeModeProfile`).
    runtime_mode_profile: Option<String>,
    args: Vec<String>,
    /// The typed knobs of a schema 2 row; a v1 file refuses it.
    profile: Option<Profile>,
    /// `[models.source]`: the origin a download recorded. Any file form accepts it.
    source: Option<ModelSource>,
    /// `[models.archive]`: the archived state of the row. Any file form accepts it.
    archive: Option<ModelArchive>,
}

/// Reads the catalog in three stages: the raw rows as written, the migration of the legacy
/// runtime settings into backend runtimes, and the cross-row validation of the result.
pub(crate) fn parse_config(input: &str) -> Result<Config, ConfigError> {
    schema_v2::check_version(input)?;
    let raw = toml::from_str::<RawConfig>(input).map_err(schema_v2::explain_layout)?;
    schema_v2::check_file(raw.schema, &raw.models, input)?;
    let (settings, legacy) = checked_settings(raw.settings)?;
    let mut backends = declared_backends(raw.backends);
    legacy.migrate_into(&mut backends);
    let models = build_models(raw.models, &mut backends)?;
    let mut config = Config {
        settings,
        backends,
        presets: build_presets(raw.presets),
        runtime_mode_profiles: build_mode_profiles(raw.runtime_mode_profiles)?,
        models,
        roles: build_roles(raw.roles)?,
        host: HostSettings::default(),
        local_config_path: None,
        local_config_loaded: false,
        user_catalog_path: None,
    };
    validate_config(&mut config)?;
    Ok(config)
}

/// The `[settings]` table of a catalog file: the checks that need nothing else, then the split
/// into the settings and the legacy runtime keys.
fn checked_settings(raw: RawSettings) -> Result<(Settings, LegacyBackendSettings), ConfigError> {
    validate_readiness_timeout(None, raw.readiness_timeout_ms)?;
    if raw.gateway_max_body_mib == Some(0) {
        return Err(ConfigError::SettingsGatewayBodyLimit);
    }
    if raw.gateway_switch_deadline_secs == Some(0) {
        return Err(ConfigError::SettingsGatewaySwitchDeadline);
    }
    if raw
        .gateway_auth
        .as_deref()
        .is_some_and(|word| word.parse::<GatewayAuth>().is_err())
    {
        return Err(ConfigError::SettingsGatewayAuth {
            value: raw.gateway_auth.unwrap_or_default(),
        });
    }
    if raw
        .gateway_routing
        .as_deref()
        .is_some_and(|word| word.parse::<GatewayRouting>().is_err())
    {
        return Err(ConfigError::SettingsGatewayRouting {
            value: raw.gateway_routing.unwrap_or_default(),
        });
    }
    // M-5: the name is read trimmed — the `Host` rule cuts its value the same way (`host_name`),
    // and a name of spaces would be the empty name that matches an empty `Host` of `:80`. An
    // empty entry, written as `""` or as `"   "`, is a typo, and the load says so.
    if raw
        .gateway_allowed_hosts
        .as_ref()
        .is_some_and(|hosts| hosts.iter().any(|host| host.trim().is_empty()))
    {
        return Err(ConfigError::SettingsGatewayAllowedHosts);
    }
    split_settings(raw)
}

/// The setting `word` writes, the default when it writes none. `checked_settings` has refused
/// every word that does not parse, so the fallback is for the word that is not there.
fn checked_word<T: std::str::FromStr + Default>(word: Option<String>) -> T {
    word.map_or_else(T::default, |word| word.parse().unwrap_or_default())
}

/// The three runtime settings an older catalog used before `[backends]` existed.
struct LegacyBackendSettings {
    llama_cpp_dir: Option<PathBuf>,
    vllm_bin: Option<PathBuf>,
    ninfer_bin: Option<PathBuf>,
}

impl LegacyBackendSettings {
    /// Adds the runtimes the legacy settings stand for. A runtime the catalog declares in
    /// `[backends]` wins over the legacy setting that would have produced the same id.
    fn migrate_into(&self, backends: &mut BTreeMap<String, BackendRuntime>) {
        if let Some(directory) = self.llama_cpp_dir.as_ref() {
            backends.entry("llama-cpp".to_string()).or_insert_with(|| {
                BackendRuntime::declared(
                    BackendKind::LlamaCpp,
                    directory.join("build/bin/llama-server"),
                )
            });
        }
        if let Some(program) = self.vllm_bin.as_ref() {
            backends
                .entry("vllm".to_string())
                .or_insert_with(|| BackendRuntime::declared(BackendKind::Vllm, program.clone()));
        }
        if let Some(program) = self.ninfer_bin.as_ref() {
            backends
                .entry("ninfer".to_string())
                .or_insert_with(|| BackendRuntime::declared(BackendKind::NInfer, program.clone()));
        }
        if self.llama_cpp_dir.is_some() {
            backends.entry("vllm".to_string()).or_insert_with(|| {
                BackendRuntime::legacy_implicit_command(BackendKind::Vllm, PathBuf::from("vllm"))
            });
            backends.entry("ninfer".to_string()).or_insert_with(|| {
                BackendRuntime::legacy_implicit_command(
                    BackendKind::NInfer,
                    PathBuf::from("ninfer-serve"),
                )
            });
        }
    }
}

fn split_settings(raw: RawSettings) -> Result<(Settings, LegacyBackendSettings), ConfigError> {
    let legacy = LegacyBackendSettings {
        llama_cpp_dir: raw.llama_cpp_dir,
        vllm_bin: raw.vllm_bin,
        ninfer_bin: raw.ninfer_bin,
    };
    let settings = Settings {
        approval_preset: raw
            .approval_preset
            .unwrap_or_else(|| raw.default_preset.clone()),
        approval_model: raw.approval_model,
        recovery_on_unexpected_exit: raw.recovery_on_unexpected_exit,
        performance_hold: raw.performance_hold,
        load_last_model: raw.load_last_model.unwrap_or(false),
        pre_start_hooks: pre_start_hooks(raw.pre_start_hooks)?,
        approval_port: raw
            .approval_port
            .unwrap_or_else(|| Port::from(DEFAULT_APPROVAL_PORT)),
        default_model: raw.default_model,
        fallback_model: raw.fallback_model,
        readiness_timeout_ms: raw.readiness_timeout_ms,
        default_preset: raw.default_preset,
        default_port: raw.default_port,
        model_dir: raw.model_dir,
        gateway_max_body_mib: raw
            .gateway_max_body_mib
            .unwrap_or(DEFAULT_GATEWAY_MAX_BODY_MIB),
        gateway_switch_dwell_secs: raw
            .gateway_switch_dwell_secs
            .unwrap_or(DEFAULT_GATEWAY_SWITCH_DWELL_SECS),
        gateway_auth: checked_word(raw.gateway_auth),
        gateway_routing: checked_word(raw.gateway_routing),
        gateway_allowed_hosts: raw.gateway_allowed_hosts.unwrap_or_default(),
        gateway_switch_max_per_minute: raw
            .gateway_switch_max_per_minute
            .unwrap_or(DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE),
        gateway_switch_deadline_secs: raw
            .gateway_switch_deadline_secs
            .unwrap_or(DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS),
        prompt_cache_writeback: raw.prompt_cache_writeback.unwrap_or(false),
        prompt_cache_stage_dir: raw
            .prompt_cache_stage_dir
            .unwrap_or_else(default_prompt_cache_stage_dir),
        prompt_cache: raw.prompt_cache.unwrap_or(true),
        prompt_cache_dir: raw
            .prompt_cache_dir
            .unwrap_or_else(default_prompt_cache_dir),
        prompt_cache_timeout_ms: raw
            .prompt_cache_timeout_ms
            .unwrap_or(DEFAULT_PROMPT_CACHE_TIMEOUT_MS),
        prompt_cache_max_entries: raw
            .prompt_cache_max_entries
            .unwrap_or(DEFAULT_PROMPT_CACHE_MAX_ENTRIES),
        prompt_cache_max_bytes: raw
            .prompt_cache_max_bytes
            .unwrap_or(DEFAULT_PROMPT_CACHE_MAX_BYTES),
    };
    Ok((settings, legacy))
}

/// The hooks of `[settings].pre_start_hooks`, each checked by `PreStartHook::new`.
fn pre_start_hooks(raw: Vec<RawPreStartHook>) -> Result<Vec<PreStartHook>, ConfigError> {
    raw.into_iter()
        .map(|hook| PreStartHook::new(hook.name, hook.url, hook.timeout_ms, hook.skip_models))
        .collect::<Result<Vec<_>, _>>()
        .map_err(ConfigError::from)
}

fn declared_backends(raw: BTreeMap<String, RawBackendRuntime>) -> BTreeMap<String, BackendRuntime> {
    raw.into_iter()
        .map(|(id, runtime)| {
            let mut backend = BackendRuntime::declared(runtime.kind, runtime.program);
            backend.runtime_dir = runtime.runtime_dir;
            (id, backend)
        })
        .collect()
}

fn build_models(
    raw: Vec<RawModel>,
    backends: &mut BTreeMap<String, BackendRuntime>,
) -> Result<Vec<ModelConfig>, ConfigError> {
    let mut models = Vec::with_capacity(raw.len());
    for model in raw {
        validate_routing_metadata(&model)?;
        validate_readiness_timeout(Some(&model.key), model.readiness_timeout_ms)?;
        let backend_kind = model
            .backend_kind
            .unwrap_or_else(|| BackendKind::from_legacy_label(&model.backend));
        let backend_runtime = model_runtime_id(&model, backend_kind, backends)?;
        models.push(model_config(model, backend_kind, backend_runtime)?);
    }
    Ok(models)
}

/// The start of the id of the runtime a row with a legacy `llama_cpp_dir` registers for itself.
pub(crate) const LEGACY_MODEL_RUNTIME_PREFIX: &str = "legacy-model-llama-cpp-";

/// The id of the runtime a model row runs on. A row that still names a `llama_cpp_dir` gets
/// its own runtime, registered here.
fn model_runtime_id(
    model: &RawModel,
    backend_kind: BackendKind,
    backends: &mut BTreeMap<String, BackendRuntime>,
) -> Result<String, ConfigError> {
    let key = || model.key.clone();
    match (&model.backend_runtime, &model.llama_cpp_dir) {
        (Some(_), Some(_)) => Err(ConfigError::RuntimeAndLegacyDirectory { model: key() }),
        (Some(runtime), None) => Ok(runtime.clone()),
        (None, None) => Ok(backend_kind.default_runtime_id().to_string()),
        (None, Some(directory)) => {
            if backend_kind != BackendKind::LlamaCpp {
                return Err(ConfigError::LegacyDirectoryBackend {
                    model: key(),
                    kind: backend_kind,
                });
            }
            let runtime_id = format!("{LEGACY_MODEL_RUNTIME_PREFIX}{}", model.key);
            let runtime = BackendRuntime::declared(
                BackendKind::LlamaCpp,
                directory.join("build/bin/llama-server"),
            );
            if backends.insert(runtime_id.clone(), runtime).is_some() {
                return Err(ConfigError::LegacyDirectoryConflict {
                    model: key(),
                    runtime: runtime_id,
                });
            }
            Ok(runtime_id)
        }
    }
}

fn model_config(
    model: RawModel,
    backend_kind: BackendKind,
    backend_runtime: String,
) -> Result<ModelConfig, ConfigError> {
    let display_name = if model.display_name.trim().is_empty() {
        model.key.clone()
    } else {
        model.display_name
    };
    let context = schema_v2::row_context(
        &model.key,
        model.context,
        model.profile.as_ref(),
        backend_kind,
    )?;
    archive::row_shape(&model.key, model.source.as_ref(), model.archive.as_ref())?;
    Ok(ModelConfig {
        key: model.key,
        display_name,
        file: model.file,
        model_ref: model.model_ref,
        mmproj: model.mmproj,
        alias: model.alias,
        served_model_id: model.served_model_id,
        purpose: model.purpose,
        context,
        quant: model.quant,
        kv: model.kv,
        backend: model.backend,
        hint: model.hint,
        traits: model.traits,
        capabilities: model.capabilities,
        routing_status: model.routing_status,
        preferred_roles: model.preferred_roles,
        task_horizons: model.task_horizons,
        architecture: model.architecture,
        active_parameters_b: model.active_parameters_b,
        speed_tier: model.speed_tier,
        prompt_cache: model.prompt_cache,
        readiness_timeout_ms: model.readiness_timeout_ms,
        runtime_mode_profile: model
            .runtime_mode_profile
            .map(RuntimeModeProfile::Unresolved),
        env: parse_env_entries(model.env)?,
        args: model.args,
        backend_runtime,
        backend_kind,
        profile: model.profile,
        source: model.source,
        archive: model.archive,
    })
}

fn build_presets(raw: BTreeMap<String, RawPreset>) -> BTreeMap<String, Vec<String>> {
    let mut presets = raw
        .into_iter()
        .map(|(name, preset)| (name, preset.args))
        .collect::<BTreeMap<_, _>>();
    presets
        .entry("balanced".to_string())
        .or_insert_with(Vec::new);
    presets
}

/// The checks that need the whole catalog: runtimes, identities, hooks, the three model
/// settings and the two preset names.
fn validate_config(config: &mut Config) -> Result<(), ConfigError> {
    config.resolve_runtime_mode_profiles()?;
    validate_backend_runtimes(config)?;
    validate_model_identities(config)?;
    validate_pre_start_hooks(config)?;
    config.default_model()?;
    config.fallback_model()?;
    config.approval_model()?;
    validate_archived_settings(config)?;
    for (setting, preset) in [
        ("default_preset", &config.settings.default_preset),
        ("approval_preset", &config.settings.approval_preset),
    ] {
        if !config.presets.contains_key(preset) {
            return Err(ConfigError::UnknownPreset {
                setting,
                preset: preset.clone(),
            });
        }
    }
    debug_assert!(
        config.runtime_mode_profiles_resolved(),
        "a validated catalog holds no runtime mode profile by its bare name"
    );
    Ok(())
}

/// A typo in `skip_models` would release the tenant on every start of its own
/// model, so unknown keys and repeated hook names are errors, not warnings.
fn validate_pre_start_hooks(config: &Config) -> Result<(), ConfigError> {
    let mut names = BTreeSet::new();
    for hook in &config.settings.pre_start_hooks {
        if !names.insert(hook.name.as_str()) {
            return Err(ConfigError::DuplicateHookName {
                name: hook.name.clone(),
            });
        }
        if let Some(unknown) = hook
            .skip_models
            .iter()
            .find(|key| !config.models.iter().any(|model| &model.key == *key))
        {
            return Err(ConfigError::HookSkipsUnknownModel {
                hook: hook.name.clone(),
                model: unknown.clone(),
            });
        }
    }
    Ok(())
}

fn validate_readiness_timeout(model: Option<&str>, value: Option<u64>) -> Result<(), ConfigError> {
    if value == Some(0) {
        return Err(match model {
            Some(model) => ConfigError::ModelReadinessTimeout {
                model: model.to_owned(),
            },
            None => ConfigError::SettingsReadinessTimeout,
        });
    }
    Ok(())
}

/// The id a row's server reports it under and a client sends for it, trimmed: the catalog's
/// `served_model_id`. Carried by exactly one row it names that row; carried by several it is a
/// **family name** (R-M3-59): the public port answers it with the model that runs, a resolve
/// that must name one model answers it with the family's preferred member when a row of the
/// family aliases it (R-M3-59b) and refuses it otherwise, and `ib doctor` notes it. An empty
/// name claims nothing.
fn model_served_name(model: &ModelConfig) -> Option<&str> {
    model
        .served_model_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
}

/// The rows that claim a name: the row that owns it on the **unique tier** (a key, an alias, a
/// role name — a name of that tier names one model), and the rows that report under it as their
/// **served id** — a name of that tier may be shared, and shared it is a family name
/// (R-M3-59).
#[derive(Default)]
struct Claim<'a> {
    unique: Option<&'a str>,
    /// Whether `unique` owns the name as an alias of a served id its row carries — the one way
    /// a unique-tier name may stand on a shared id (R-M3-59b). A key never does.
    unique_is_family_alias: bool,
    served: Vec<&'a str>,
}

fn name_collision(name: &str, previous: &str, key: &str) -> ConfigError {
    ConfigError::IdentityCollision {
        name: name.to_owned(),
        previous: previous.to_owned(),
        key: key.to_owned(),
    }
}

/// Claim a name of the unique tier — the row's key, or one of its aliases — for `key`: no
/// other row may own the name, in either tier. The exception R-M3-59b rules in: an **alias**
/// of a served id the row itself carries is allowed — when the id is shared it is a family
/// name, and the alias names the family's preferred member, with at most one row doing it. A
/// key has no such exception: a key of a shared id, or of another row's id, has no answer
/// that is the same in both readings.
fn claim_unique<'a>(
    claims: &mut BTreeMap<&'a str, Claim<'a>>,
    name: &'a str,
    key: &'a str,
    alias_of_own_served_id: bool,
) -> Result<(), ConfigError> {
    let claim = claims.entry(name).or_default();
    if let Some(owner) = claim.unique.filter(|owner| *owner != key) {
        return Err(name_collision(name, owner, key));
    }
    if !alias_of_own_served_id && let Some(owner) = claim.served.first().copied() {
        return Err(name_collision(name, owner, key));
    }
    claim.unique = Some(key);
    claim.unique_is_family_alias = alias_of_own_served_id;
    Ok(())
}

/// Claim `key`'s served id: only names of `key` itself may stand on it, and rows that carry
/// the id stack up into the family (R-M3-59). The exception R-M3-59b adds: a name a family
/// row **aliases** may stand on the id too — the alias names the family's preferred member —
/// so the collision is refused unless the owner of the name carries the id **and** owns the
/// name as such an alias. A key that is a shared id is refused whichever row comes first.
fn claim_served<'a>(
    claims: &mut BTreeMap<&'a str, Claim<'a>>,
    name: &'a str,
    key: &'a str,
) -> Result<(), ConfigError> {
    let claim = claims.entry(name).or_default();
    let family_alias = claim.unique_is_family_alias;
    if let Some(owner) = claim
        .unique
        .filter(|owner| *owner != key && !(family_alias && claim.served.contains(owner)))
    {
        return Err(name_collision(name, owner, key));
    }
    if !claim.served.contains(&key) {
        claim.served.push(key);
    }
    Ok(())
}

/// Claim a role name: unique among role names, and owned by no other row in either tier. A
/// name of the model the role names — its key, one of its aliases, the id it reports under,
/// family or not — is refused as the own-model defect (R-M3-36, R-M3-59): a role named like a
/// name of its own model is a name `named` wins over the role tier, so the role's mode is
/// dropped without a word.
fn claim_role<'a>(
    claims: &mut BTreeMap<&'a str, Claim<'a>>,
    name: &'a str,
    model: &'a str,
) -> Result<(), ConfigError> {
    let (unique, served) = claims.get(name).map_or((None, Vec::new()), |claim| {
        (claim.unique, claim.served.clone())
    });
    if unique == Some(model) || served.contains(&model) {
        return Err(ConfigError::RoleNamesItsOwnModel {
            role: name.to_owned(),
            model: model.to_owned(),
        });
    }
    if let Some(owner) = unique.or_else(|| served.first().copied()) {
        return Err(ConfigError::RoleNameCollision {
            role: name.to_owned(),
            requested: model.to_owned(),
            owner: owner.to_owned(),
        });
    }
    claims.entry(name).or_default().unique = Some(model);
    Ok(())
}

fn validate_model_identities(config: &Config) -> Result<(), ConfigError> {
    let mut keys = BTreeSet::new();
    for model in &config.models {
        if model.key.trim().is_empty() {
            return Err(ConfigError::EmptyModelKey);
        }
        if !keys.insert(model.key.as_str()) {
            return Err(ConfigError::DuplicateModelKey {
                key: model.key.clone(),
            });
        }
    }
    // R-M3-59: a key, an alias and a role name are unique across the catalog, and none of
    // them may equal the served id of a **different** row. A served id may be shared by
    // several rows; the shared id is a family name, not a collision. R-M3-59b: an alias of
    // the shared id is allowed when the aliasing row itself carries it — the alias names
    // the family's preferred member — and refused when it does not.
    let mut claims: BTreeMap<&str, Claim<'_>> = BTreeMap::new();
    for model in &config.models {
        let key = model.key.as_str();
        let served = model_served_name(model);
        claim_unique(&mut claims, key, key, false)?;
        for name in alias_names(&model.alias) {
            claim_unique(&mut claims, name, key, served == Some(name))?;
        }
        if let Some(id) = served {
            claim_served(&mut claims, id, key)?;
        }
    }
    for role in config.roles.values() {
        claim_role(&mut claims, &role.name, &role.model)?;
    }
    Ok(())
}

fn validate_backend_runtimes(config: &Config) -> Result<(), ConfigError> {
    for model in &config.models {
        let runtime = config.backends.get(&model.backend_runtime).ok_or_else(|| {
            ConfigError::MissingRuntimeForKind {
                model: model.key.clone(),
                runtime: model.backend_runtime.clone(),
                kind: model.backend_kind,
            }
        })?;
        if runtime.kind != model.backend_kind {
            return Err(ConfigError::RuntimeKindMismatch {
                model: model.key.clone(),
                model_kind: model.backend_kind,
                runtime: model.backend_runtime.clone(),
                runtime_kind: runtime.kind,
            });
        }
    }
    Ok(())
}

fn validate_routing_metadata(model: &RawModel) -> Result<(), ConfigError> {
    if !matches!(
        model.routing_status.as_str(),
        "qualified" | "experimental" | "manual" | "disabled"
    ) {
        return Err(ConfigError::RoutingStatus {
            model: model.key.clone(),
            got: model.routing_status.clone(),
        });
    }

    validate_routing_tokens(&model.key, "traits", &model.traits)?;
    validate_routing_tokens(&model.key, "capabilities", &model.capabilities)?;
    validate_routing_tokens(&model.key, "preferred_roles", &model.preferred_roles)?;
    validate_routing_tokens(&model.key, "task_horizons", &model.task_horizons)?;

    for horizon in &model.task_horizons {
        if !matches!(horizon.as_str(), "short" | "medium" | "long") {
            return Err(ConfigError::TaskHorizon {
                model: model.key.clone(),
                token: horizon.clone(),
            });
        }
    }
    if !matches!(
        model.speed_tier.as_str(),
        "unknown" | "slow" | "medium" | "fast" | "very-fast"
    ) {
        return Err(ConfigError::SpeedTier {
            model: model.key.clone(),
            got: model.speed_tier.clone(),
        });
    }
    if !model.architecture.is_empty() && !is_normalized_routing_token(&model.architecture) {
        return Err(ConfigError::Architecture {
            model: model.key.clone(),
            got: model.architecture.clone(),
        });
    }
    if model.active_parameters_b == Some(0) {
        return Err(ConfigError::ActiveParametersZero {
            model: model.key.clone(),
        });
    }
    if model.routing_status == "qualified"
        && (model.capabilities.is_empty() || model.preferred_roles.is_empty())
    {
        return Err(ConfigError::QualifiedWithoutRouting {
            model: model.key.clone(),
        });
    }
    Ok(())
}

fn validate_routing_tokens(
    model_key: &str,
    field: &'static str,
    tokens: &[String],
) -> Result<(), ConfigError> {
    let mut seen = BTreeSet::new();
    for token in tokens {
        if !is_normalized_routing_token(token) {
            return Err(ConfigError::RoutingToken {
                model: model_key.to_owned(),
                field,
                token: token.clone(),
            });
        }
        if !seen.insert(token.as_str()) {
            return Err(ConfigError::DuplicateRoutingToken {
                model: model_key.to_owned(),
                field,
                token: token.clone(),
            });
        }
    }
    Ok(())
}

fn is_normalized_routing_token(token: &str) -> bool {
    token.split('-').all(|part| {
        !part.is_empty()
            && part
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
    })
}

fn parse_env_entries(entries: Vec<String>) -> Result<Vec<(String, String)>, ConfigError> {
    entries
        .into_iter()
        .map(|entry| {
            let (key, value) = entry.split_once('=').ok_or_else(|| ConfigError::EnvEntry {
                entry: entry.clone(),
            })?;
            if key.is_empty() {
                return Err(ConfigError::EnvKeyEmpty {
                    entry: entry.clone(),
                });
            }
            if !key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                return Err(ConfigError::EnvKeyUnsupported {
                    key: key.to_owned(),
                });
            }
            Ok((key.to_string(), value.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::pre_start_hook::HookError;
    use super::*;

    fn minimal_config(routing_metadata: &str) -> String {
        format!(
            r#"
[settings]
default_model = "minimal"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama.cpp"
model_dir = "/tmp/models"

[[models]]
key = "minimal"
file = "minimal.gguf"
alias = "minimal"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
{routing_metadata}
args = []
"#
        )
    }

    fn minimal_config_with_settings(settings: &str, model: &str) -> String {
        minimal_config(model).replacen(
            "model_dir = \"/tmp/models\"",
            &format!("model_dir = \"/tmp/models\"\n{settings}"),
            1,
        )
    }

    /// A catalog of `rows` rows, every one of them reporting under `fam`: the shape R-M3-59
    /// rules in — one served id, many rows (a family name). The first row is the fixture's
    /// `minimal`; the added rows are `row2` … `row{rows}`, each with its own key and alias.
    fn family_catalog(rows: usize) -> String {
        let mut text = minimal_config("served_model_id = \"fam\"");
        for n in 2..=rows {
            text = with_second_model(&text, &format!("row{n}"), &format!("alias{n}"));
            text.push_str("served_model_id = \"fam\"\n");
        }
        text
    }

    fn with_second_model(input: &str, key: &str, alias: &str) -> String {
        let source = minimal_config("");
        let row = source
            .split_once("[[models]]")
            .unwrap()
            .1
            .replace("key = \"minimal\"", &format!("key = {key:?}"))
            .replace("alias = \"minimal\"", &format!("alias = {alias:?}"));
        format!("{input}\n[[models]]{row}")
    }

    /// The text a client reads for a port that does not fit 16 bits: the parser's, location
    /// and all. It was `u16`'s before `Port` and must stay so, since `Port` is transparent.
    #[test]
    fn a_port_beyond_sixteen_bits_is_refused_with_the_parsers_text() {
        let catalog = minimal_config("").replace("default_port = 8081", "default_port = 70000");
        assert_eq!(
            parse_config(&catalog).unwrap_err().to_string(),
            "TOML parse error at line 5, column 16\n  |\n5 | default_port = 70000\n  |                ^^^^^\ninvalid value: integer `70000`, expected u16\n"
        );
        let approval = minimal_config_with_settings("approval_port = 65536", "");
        assert_eq!(
            parse_config(&approval).unwrap_err().to_string(),
            "TOML parse error at line 8, column 17\n  |\n8 | approval_port = 65536\n  |                 ^^^^^\ninvalid value: integer `65536`, expected u16\n"
        );
        assert!(parse_config(&minimal_config("").replace("8081", "65535")).is_ok());
    }

    #[test]
    fn rejects_unknown_default_and_approval_presets() {
        let bad_default = minimal_config("").replace(
            "default_preset = \"balanced\"",
            "default_preset = \"misspelled\"",
        );
        let error = parse_config(&bad_default).unwrap_err().to_string();
        assert!(
            error.contains("default_preset") && error.contains("misspelled"),
            "{error}"
        );
        let bad_approval = minimal_config_with_settings(
            "approval_model = \"minimal\"\napproval_preset = \"missing-approval\"",
            "",
        );
        let error = parse_config(&bad_approval).unwrap_err().to_string();
        assert!(
            error.contains("approval_preset") && error.contains("missing-approval"),
            "{error}"
        );
        let configured = format!("{bad_approval}\n[presets.missing-approval]\nargs = []\n");
        assert!(parse_config(&configured).is_ok());
    }

    #[test]
    fn starter_catalog_is_minimal_and_portable() {
        let starter: toml::Table = include_str!("../../inference-brain.models.toml")
            .parse()
            .unwrap();
        assert_eq!(
            starter.get("schema").and_then(toml::Value::as_integer),
            Some(2),
            "the shipped starter is written in the current schema, so the product's typed profile
             edits apply to a fresh catalog without a migration (T-09N)"
        );
        let config = parse_config(include_str!("../../inference-brain.models.toml")).unwrap();
        assert_eq!(config.models.len(), 1);
        assert_eq!(config.settings.default_model, "example-gguf");
        assert_eq!(config.fallback_model_key(), "example-gguf");
        assert!(!config.settings.prompt_cache);
        assert!(config.settings.pre_start_hooks.is_empty());
        let model = config.default_model().unwrap();
        assert_eq!(model.alias, "default");
        assert_eq!(model.context, 8192);
        assert_eq!(model.backend_kind(), BackendKind::LlamaCpp);
        assert!(model.args.is_empty());
        assert!(model.hint.is_empty());
        assert!(model.runtime_mode_profile.is_none());
        assert_eq!(model.routing_status, "manual");
        for path in std::iter::once(config.settings.model_dir.as_path())
            .chain(
                config
                    .backends
                    .values()
                    .map(|runtime| runtime.program.as_path()),
            )
            .chain(
                config
                    .backends
                    .values()
                    .filter_map(|runtime| runtime.runtime_dir.as_deref()),
            )
            .chain(std::iter::once(Path::new(&model.file)))
        {
            assert!(
                path.is_relative()
                    && !path.starts_with("~")
                    && !path
                        .components()
                        .any(|part| part == std::path::Component::ParentDir),
                "nonportable catalog path: {}",
                path.display()
            );
        }
    }

    #[test]
    fn rejects_duplicate_keys_and_lookup_alias_collisions() {
        for (key, alias) in [("minimal", "second"), ("second", "minimal")] {
            let error = parse_config(&with_second_model(&minimal_config(""), key, alias))
                .expect_err("duplicate model identity must be rejected")
                .to_string();
            assert!(error.contains("minimal"), "{error}");
            assert!(
                error.contains("duplicate") || error.contains("collision"),
                "{error}"
            );
        }
    }

    /// A key, an alias and a role name are names of one model: a name of those kinds two models
    /// claim is refused at load, naming both of them, which is what lets the routing of the
    /// public port read a name in tiers without a row order deciding the answer. A **served
    /// model id** is the exception R-M3-59 rules in: several rows may carry one, and that name
    /// is a family, not a model.
    /// A key that is the id a family shares is refused in either order of the rows: the key
    /// would name one model while the id names the family (R-M3-59). The alias exception of
    /// R-M3-59b covers an alias, never a key.
    #[test]
    fn a_key_that_is_a_shared_served_id_is_refused_in_either_order() {
        let family = family_catalog(2);
        // The row with the key `fam` comes second: its key meets the family the first row began.
        let key_second = family.replacen("key = \"row2\"", "key = \"fam\"", 1);
        let error = parse_config(&key_second)
            .expect_err("a key may not be a shared served id")
            .to_string();
        assert!(error.contains("collision `fam`"), "{error}");
        // The row with the key `fam` comes first: the second row's served id meets that key.
        let key_first = family
            .replacen("key = \"minimal\"", "key = \"fam\"", 1)
            .replacen("default_model = \"minimal\"", "default_model = \"fam\"", 1);
        let error = parse_config(&key_first)
            .expect_err("a key may not be a shared served id, whichever row comes first")
            .to_string();
        assert!(error.contains("collision `fam`"), "{error}");
    }

    #[test]
    fn a_name_two_models_claim_is_refused_naming_both() {
        let base = with_second_model(&minimal_config(""), "second", "other");

        // A served id that is another row's key.
        let served_key = base.replace(
            "key = \"second\"",
            "key = \"second\"\nserved_model_id = \"minimal\"",
        );
        let error = parse_config(&served_key)
            .expect_err("a served id may not be another model's key")
            .to_string();
        assert!(error.contains("collision `minimal`"), "{error}");
        assert!(error.contains("`second`"), "{error}");

        // One served id for two rows is **no collision** (R-M3-59). This is the part of this
        // test that pinned "one served id cannot name two models" — the behaviour the ruling
        // reverses. The family load, its routing, its CLI refusal and its doctor note are pinned
        // by the R-M3-59 tests beside this one; the served id here is only checked to load.
        let shared = base
            .replace(
                "alias = \"minimal\"",
                "alias = \"minimal\"\nserved_model_id = \"shared\"",
            )
            .replace(
                "key = \"second\"",
                "key = \"second\"\nserved_model_id = \"shared\"",
            );
        parse_config(&shared).expect("a shared served id is a family name, not a collision");

        // A role named like a model's own name.
        let role = format!("{base}\n[roles]\nminimal = {{ model = \"second\" }}\n");
        let error = parse_config(&role)
            .expect_err("a role name may not be a model's name")
            .to_string();
        assert!(error.contains("role name collision `minimal`"), "{error}");
        assert!(error.contains("`second`"), "{error}");
        assert!(error.contains("`minimal`"), "{error}");

        // A role named after the model it names is no collision and no role: the name is the key
        // of the model the role names, `named` wins over the role tier, and the role's mode is
        // dropped without a word. It is refused at the load, naming the role (R-M3-36).
        let own = format!("{base}\n[roles]\nsecond = {{ model = \"second\" }}\n");
        let error = parse_config(&own)
            .expect_err("a role may not be named like its own model's key")
            .to_string();
        assert!(error.contains("role `second`"), "{error}");
        assert!(error.contains("its own model `second`"), "{error}");
        assert!(error.contains("mode"), "{error}");
        // The same with a mode asked: the role's whole pair is refused, not the mode.
        let own_mode =
            format!("{base}\n[roles]\nsecond = {{ model = \"second\", mode = \"fast\" }}\n");
        let error = parse_config(&own_mode)
            .expect_err("the name, not the mode, is the defect")
            .to_string();
        assert!(error.contains("role `second`"), "{error}");
    }

    /// R-M3-36 read to the end (C2 m6): the model's own names are its key, **each of its aliases**
    /// and **the served model id** of its entry, and a role of any of them is the same defect as a
    /// role of the key — `named` wins over the role tier, so the request reaches the model with no
    /// mode and the role's mode is dropped without a word. One `ConfigError::RoleNamesItsOwnModel`
    /// for all three spellings, naming the role; a role of a job-name is accepted beside them.
    #[test]
    fn a_role_naming_its_own_model_by_alias_or_served_id_is_refused() {
        let base = with_second_model(&minimal_config(""), "second", "other");

        // The role's name is the **alias** of the model it names.
        let by_alias = format!("{base}\n[roles]\nother = {{ model = \"second\" }}\n");
        let error = parse_config(&by_alias)
            .expect_err("a role may not be named like its own model's alias")
            .to_string();
        assert!(error.contains("role `other`"), "{error}");
        assert!(error.contains("its own model `second`"), "{error}");

        // The role's name is the **served model id** of the model it names, with a mode asked:
        // the whole pair is refused, and the sentence says what the mode would have been.
        let served = base.replace(
            "key = \"second\"",
            "key = \"second\"\nserved_model_id = \"spk-second\"",
        );
        let by_served_id =
            format!("{served}\n[roles]\nspk-second = {{ model = \"second\", mode = \"fast\" }}\n");
        let error = parse_config(&by_served_id)
            .expect_err("a role may not be named like its own model's served id")
            .to_string();
        assert!(error.contains("role `spk-second`"), "{error}");
        assert!(error.contains("its own model `second`"), "{error}");
        assert!(error.contains("mode"), "{error}");

        // A name the model does not own, and a role that asks no mode, are the same catalog's
        // ordinary shape: the own-model check refuses the pair and nothing else.
        let job = format!("{served}\n[roles]\ncoder = {{ model = \"second\" }}\n");
        parse_config(&job).expect("a role of a job-name is the catalog's business");
    }

    /// R-M3-59: a served id several rows carry is a **family name**, not a collision. The
    /// catalog shape that loaded on `main` — many rows under one served id — loads: the name
    /// rule refuses a shared key, alias or role name, and a unique name of one row that is the
    /// served id of another, and it lets the family stand.
    #[test]
    fn a_served_id_many_rows_share_loads() {
        let config = parse_config(&family_catalog(23)).expect(
            "23 rows under one served id load: the shared served id is the catalog's shape",
        );
        assert_eq!(config.models.len(), 23);
        assert_eq!(
            config
                .default_model()
                .expect("the default names a key, and the key resolves")
                .key,
            "minimal"
        );
    }

    /// R-M3-59: a shared served id names no single model. `Config::resolve_model` — the CLI's
    /// and the control socket's door, `ib switch <name>` — refuses it with a typed error naming
    /// the id, the number of rows that share it, and the way out: name a key or an alias.
    #[test]
    fn a_shared_served_id_is_refused_naming_the_id_and_the_rows() {
        let config = parse_config(&family_catalog(4)).unwrap();
        let error = config
            .resolve_model("fam")
            .expect_err("a family id names no single model");
        let text = error.to_string();
        assert!(text.contains("`fam`"), "{text}");
        assert!(text.contains('4'), "{text}");
        assert!(text.contains("key") && text.contains("alias"), "{text}");
        // The key tier is untouched: a row's own key still resolves, family beside it.
        assert_eq!(config.resolve_model("row2").unwrap().key, "row2");
        // A served id exactly one row carries is no family, and resolves as it always did.
        let solo = parse_config(&family_catalog(1)).unwrap();
        assert!(
            solo.resolve_model("fam").is_err(),
            "one row carries the id: the name resolves the way it always has"
        );
    }

    /// R-M3-59 keeps the unique tier intact: a key must not equal a served id of a
    /// **different** row, shared or not. The refusal names both rows, in both orders.
    #[test]
    fn a_key_equal_to_a_shared_served_id_of_other_rows_is_refused() {
        // The family first, the claiming key last.
        let catalog = with_second_model(&family_catalog(2), "fam", "alias-fam");
        let error = parse_config(&catalog)
            .expect_err("a key may not claim a family's name")
            .to_string();
        assert!(error.contains("collision `fam`"), "{error}");
        assert!(error.contains("`fam`"), "{error}");
        assert!(error.contains("minimal"), "{error}");

        // The claiming key first, the family after: the served insertion hits the key.
        let head = minimal_config("")
            .replace("default_model = \"minimal\"", "default_model = \"fam\"")
            .replace("key = \"minimal\"", "key = \"fam\"")
            .replace("alias = \"minimal\"", "alias = \"alias-fam\"");
        let first = with_second_model(&head, "a", "alias-a")
            .replace("key = \"a\"", "key = \"a\"\nserved_model_id = \"fam\"");
        let with_family = with_second_model(&first, "b", "alias-b")
            .replace("key = \"b\"", "key = \"b\"\nserved_model_id = \"fam\"");
        let error = parse_config(&with_family)
            .expect_err("a served id may not be another model's key, family or not")
            .to_string();
        assert!(error.contains("collision `fam`"), "{error}");
        assert!(error.contains("between `fam` and `a`"), "{error}");
    }

    /// R-M3-59 keeps role names unique as well: a role named like a family's served id is
    /// refused — as its own model's name when the role names a row of the family, and as a
    /// collision with the family when it names a row outside it.
    #[test]
    fn a_role_name_equal_to_a_shared_served_id_is_refused() {
        // Rows `minimal` and `row2` share `fam`; `row3` is outside the family.
        let base = family_catalog(2);
        let with_stranger = with_second_model(&base, "row3", "alias3");
        let own = format!("{base}\n[roles]\nfam = {{ model = \"minimal\" }}\n");
        let error = parse_config(&own)
            .expect_err("a role may not be named like a family its model is of")
            .to_string();
        assert!(error.contains("role `fam`"), "{error}");
        assert!(error.contains("its own model `minimal`"), "{error}");
        let foreign = format!("{with_stranger}\n[roles]\nfam = {{ model = \"row3\" }}\n");
        let error = parse_config(&foreign)
            .expect_err("a role may not claim a family's name")
            .to_string();
        assert!(error.contains("role name collision `fam`"), "{error}");
        assert!(error.contains("row3"), "{error}");
    }

    /// R-M3-59b: the catalog shape that still does not load on top of R-M3-59 — a family whose
    /// **default row** also aliases the shared id, the alias naming the family's preferred
    /// member — loads: an alias equal to a shared served id is allowed when the aliasing row
    /// itself carries the id.
    #[test]
    fn a_family_name_aliased_by_the_default_row_loads() {
        let catalog = family_catalog(23).replace("alias = \"minimal\"", "alias = \"minimal, fam\"");
        let config =
            parse_config(&catalog).expect("an alias of a shared id the row itself carries loads");
        assert_eq!(config.models.len(), 23);
        assert_eq!(
            config
                .default_model()
                .expect("the default names a key, and the key resolves")
                .key,
            "minimal"
        );
    }

    /// R-M3-59b: a shared served id aliased by one of its own rows no longer refuses a
    /// resolve that must name one model: `Config::resolve_model` answers it with the member
    /// the alias names. A shared id no row aliases keeps the typed refusal of R-M3-59.
    #[test]
    fn a_shared_id_aliased_by_a_family_row_resolves_to_that_row() {
        let catalog = family_catalog(2).replace("alias = \"minimal\"", "alias = \"minimal, fam\"");
        let config = parse_config(&catalog)
            .expect("one alias of a shared id is the family's preferred member");
        assert_eq!(
            config
                .resolve_model("fam")
                .expect("an alias names one model")
                .key,
            "minimal"
        );
        // The key tier is untouched: the family's rows still resolve by key.
        assert_eq!(config.resolve_model("row2").unwrap().key, "row2");
        // A shared id no row aliases keeps the typed refusal of R-M3-59.
        let unaliased = parse_config(&family_catalog(4)).unwrap();
        let error = unaliased
            .resolve_model("fam")
            .expect_err("a family id with no alias names no single model");
        assert!(error.to_string().contains("`fam`"), "{error}");
    }

    /// R-M3-59b: at most one row may alias a given shared served id. Two rows that alias it
    /// are refused with the existing collision error that names both of them.
    #[test]
    fn two_rows_aliasing_the_same_shared_id_are_refused() {
        let catalog = family_catalog(2)
            .replace("alias = \"minimal\"", "alias = \"minimal, fam\"")
            .replace("alias = \"alias2\"", "alias = \"alias2, fam\"");
        let error = parse_config(&catalog)
            .expect_err("one alias of a shared id names the preferred member; two do not")
            .to_string();
        assert!(error.contains("collision `fam`"), "{error}");
        assert!(error.contains("`minimal`"), "{error}");
        assert!(error.contains("`row2`"), "{error}");
    }

    /// R-M3-59b keeps the R-M3-59 collision: an alias equal to a served id the aliasing row
    /// does **not** carry is a collision, shared id or not.
    #[test]
    fn an_alias_equal_to_a_shared_id_the_row_does_not_carry_is_refused() {
        let catalog =
            with_second_model(&minimal_config("served_model_id = \"fam\""), "row2", "fam");
        let error = parse_config(&catalog)
            .expect_err("an alias of a shared id the row does not carry stays a collision")
            .to_string();
        assert!(error.contains("collision `fam`"), "{error}");
        assert!(error.contains("`row2`"), "{error}");
    }

    #[test]
    fn ambiguous_shared_artifacts_are_not_resolved_by_catalog_order() {
        let config =
            parse_config(&with_second_model(&minimal_config(""), "second", "second")).unwrap();
        assert!(config.model("minimal.gguf").is_none());
        let error = config
            .resolve_model("minimal.gguf")
            .unwrap_err()
            .to_string();
        assert!(error.contains("ambiguous model"), "{error}");
        assert!(error.contains("minimal, second"), "{error}");
        assert!(error.contains("exact model key"), "{error}");
    }

    #[test]
    fn exact_key_wins_over_another_models_artifact_stem() {
        let input = minimal_config("").replace("file = \"minimal.gguf\"", "file = \"second.gguf\"");
        let config = parse_config(&with_second_model(&input, "second", "other-alias")).unwrap();
        assert_eq!(config.model("second").unwrap().key, "second");
    }

    #[test]
    fn rejects_unknown_fields_at_every_catalog_level() {
        for input in [
            format!("typo = true\n{}", minimal_config("")),
            minimal_config_with_settings("typo = true", ""),
            minimal_config("typo = true"),
        ] {
            let error = parse_config(&input)
                .expect_err("unknown fields must be rejected")
                .to_string();
            assert!(error.contains("unknown field `typo`"), "{error}");
        }
    }

    #[test]
    fn rejects_zero_readiness_timeouts() {
        for input in [
            minimal_config_with_settings("readiness_timeout_ms = 0", ""),
            minimal_config("readiness_timeout_ms = 0"),
        ] {
            let error = parse_config(&input)
                .expect_err("zero timeout must be rejected")
                .to_string();
            assert!(
                error.contains("readiness_timeout_ms must be greater than zero"),
                "{error}"
            );
        }
    }

    const HOOK: &str = "[[settings.pre_start_hooks]]\nname = \"tenant\"\nurl = \"http://127.0.0.1:8765/api/gpu/release\"\n";

    #[test]
    fn pre_start_hooks_default_to_none() {
        let config = parse_config(&minimal_config("")).unwrap();
        assert!(config.settings.pre_start_hooks.is_empty());
    }

    #[test]
    fn parses_pre_start_hooks_with_defaults_and_skip_models() {
        let settings = format!(
            "{HOOK}timeout_ms = 20000\nskip_models = [\"minimal\"]\n\n[[settings.pre_start_hooks]]\nname = \"second\"\nurl = \"http://localhost:9/x\"\n"
        );
        let config = parse_config(&minimal_config_with_settings(&settings, "")).unwrap();
        let hooks = &config.settings.pre_start_hooks;
        assert_eq!(hooks.len(), 2);
        assert_eq!(hooks[0].name, "tenant");
        assert_eq!(hooks[0].url, "http://127.0.0.1:8765/api/gpu/release");
        assert_eq!(hooks[0].timeout_ms, 20_000);
        assert_eq!(hooks[0].skip_models, ["minimal"]);
        assert!(!hooks[0].applies_to("minimal"));
        assert!(hooks[0].applies_to("other"));
        assert_eq!(hooks[1].timeout_ms, pre_start_hook::DEFAULT_TIMEOUT_MS);
        assert!(hooks[1].skip_models.is_empty());
    }

    #[test]
    fn rejects_non_loopback_hook_urls_at_load() {
        for url in [
            "http://example.com/release",
            "http://192.168.1.5:8765/release",
            "https://127.0.0.1:8765/release",
            "http://user@127.0.0.1:8765/release",
        ] {
            let settings =
                format!("[[settings.pre_start_hooks]]\nname = \"tenant\"\nurl = \"{url}\"\n");
            let error = parse_config(&minimal_config_with_settings(&settings, ""))
                .expect_err("non-loopback hook must be rejected")
                .to_string();
            assert!(error.contains("pre_start_hooks `tenant`"), "{url}: {error}");
        }
    }

    #[test]
    fn rejects_invalid_pre_start_hook_entries() {
        for (extra, message) in [
            ("timeout_ms = 0\n", "timeout_ms"),
            ("timeout_ms = 600000\n", "timeout_ms"),
            ("skip_models = [\"absent\"]\n", "unknown model key `absent`"),
            ("typo = true\n", "unknown field `typo`"),
        ] {
            let error = parse_config(&minimal_config_with_settings(&format!("{HOOK}{extra}"), ""))
                .expect_err(message)
                .to_string();
            assert!(error.contains(message), "{extra}: {error}");
        }
        let duplicate = format!("{HOOK}\n{HOOK}");
        let error = parse_config(&minimal_config_with_settings(&duplicate, ""))
            .unwrap_err()
            .to_string();
        assert!(error.contains("used more than once"), "{error}");
    }

    #[test]
    fn skip_models_must_be_catalog_keys_not_aliases() {
        let input = minimal_config("model_ref = \"org/shared\"");
        let settings = format!("{HOOK}skip_models = [\"org/shared\"]\n");
        let error = parse_config(&input.replacen(
            "model_dir = \"/tmp/models\"",
            &format!("model_dir = \"/tmp/models\"\n{settings}"),
            1,
        ))
        .unwrap_err()
        .to_string();
        assert!(error.contains("unknown model key"), "{error}");
    }

    #[test]
    fn rejects_unknown_fallback_model() {
        let error = parse_config(&minimal_config_with_settings(
            "fallback_model = \"absent\"",
            "",
        ))
        .expect_err("fallback selector must resolve")
        .to_string();
        assert!(error.contains("fallback model"), "{error}");
    }

    #[test]
    fn distinct_model_references_and_shared_aliases_are_validated() {
        let input = minimal_config("model_ref = \"org/shared\"");
        let mut config =
            parse_config(&with_second_model(&input, "second", "second-alias")).unwrap();
        assert_eq!(config.resolve_model("second-alias").unwrap().key, "second");
        assert_eq!(config.resolve_model("org/shared").unwrap().key, "minimal");
        config.models[1].model_ref = Some("org/shared".to_string());
        assert!(
            config
                .resolve_model("org/shared")
                .unwrap_err()
                .to_string()
                .contains("minimal, second")
        );

        let input = minimal_config("").replace("alias = \"minimal\"", "alias = \"shared\"");
        assert!(
            parse_config(&with_second_model(&input, "second", "shared"))
                .unwrap_err()
                .to_string()
                .contains("collision")
        );
    }

    #[test]
    fn readiness_timeout_prefers_model_then_settings_then_backend_default() {
        let backend_default = Duration::from_secs(30);
        let mut config = parse_config(&minimal_config_with_settings(
            "readiness_timeout_ms = 120000",
            "readiness_timeout_ms = 240000",
        ))
        .unwrap();
        assert_eq!(
            config.readiness_timeout(&config.models[0], backend_default),
            Duration::from_secs(240)
        );
        config.models[0].readiness_timeout_ms = None;
        assert_eq!(
            config.readiness_timeout(&config.models[0], backend_default),
            Duration::from_secs(120)
        );
        config.settings.readiness_timeout_ms = None;
        assert_eq!(
            config.readiness_timeout(&config.models[0], backend_default),
            backend_default
        );
    }

    #[test]
    fn explicit_fallback_is_independent_and_legacy_default_remains_compatible() {
        let input = minimal_config_with_settings("fallback_model = \"safe-alias\"", "");
        let config = parse_config(&with_second_model(&input, "safe", "safe-alias")).unwrap();
        assert_eq!(config.default_model().unwrap().key, "minimal");
        assert_eq!(config.fallback_model().unwrap().key, "safe");
        assert_eq!(config.fallback_model_key(), "safe-alias");
        let legacy = parse_config(&minimal_config("")).unwrap();
        assert_eq!(
            legacy.fallback_model().unwrap(),
            legacy.default_model().unwrap()
        );
    }

    #[test]
    fn prompt_cache_writeback_is_an_explicit_optional_policy() {
        let defaults = parse_config(&minimal_config("")).unwrap();
        assert!(!defaults.settings.prompt_cache_writeback);
        let configured = parse_config(&minimal_config_with_settings(
            "prompt_cache_writeback = true\nprompt_cache_stage_dir = \"/tmp/private-stages\"",
            "",
        ))
        .unwrap();
        assert!(configured.settings.prompt_cache_writeback);
        assert_eq!(
            configured.settings.prompt_cache_stage_dir,
            PathBuf::from("/tmp/private-stages")
        );
    }

    #[test]
    fn prompt_cache_byte_budget_has_default_and_configurable_override() {
        let legacy = parse_config(&minimal_config("")).unwrap();
        assert_eq!(
            legacy.prompt_cache_settings().max_bytes,
            16 * 1024 * 1024 * 1024
        );
        let config = parse_config(&minimal_config_with_settings(
            "prompt_cache_max_bytes = 123456",
            "",
        ))
        .unwrap();
        assert_eq!(config.prompt_cache_settings().max_bytes, 123456);
    }

    #[test]
    fn runtime_mode_profile_must_be_a_name_the_catalog_answers() {
        let config = parse_config(&minimal_config("runtime_mode_profile = \"qwen38\"")).unwrap();
        assert_eq!(
            config.models[0].runtime_mode_profile,
            Some(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen38))
        );
        assert_eq!(
            parse_config(&minimal_config("runtime_mode_profile = \"qwne38\""))
                .unwrap_err()
                .to_string(),
            "model `minimal` runtime_mode_profile `qwne38` is no built-in profile and no profile \
of the catalog; the names are: qwen, qwen38, qwen40b"
        );
    }

    fn model_with_backend(backend: &str) -> ModelConfig {
        let input = minimal_config("").replacen(
            r#"backend = "raw llama.cpp""#,
            &format!(r#"backend = "{backend}""#),
            1,
        );
        parse_config(&input)
            .unwrap()
            .models
            .into_iter()
            .next()
            .unwrap()
    }

    #[test]
    fn parses_named_backend_runtimes_and_assigns_kind_default_ids() {
        let input = minimal_config("")
            .replace("llama_cpp_dir = \"/tmp/llama.cpp\"\n", "")
            .replacen(
                "model_dir = \"/tmp/models\"",
                "model_dir = \"/tmp/models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"/opt/llama/llama-server\"",
                1,
            );

        let config = parse_config(&input).unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(model.backend_runtime, "llama-cpp");
        assert_eq!(config.backends["llama-cpp"].kind, BackendKind::LlamaCpp);
        assert_eq!(
            config.backend_program(model).unwrap(),
            Path::new("/opt/llama/llama-server")
        );
    }

    #[test]
    fn validates_model_runtime_kind_match_with_actionable_names() {
        let input = minimal_config("backend_runtime = \"worker\"")
            .replace("llama_cpp_dir = \"/tmp/llama.cpp\"\n", "")
            .replacen(
                "model_dir = \"/tmp/models\"",
                "model_dir = \"/tmp/models\"\n\n[backends.worker]\nkind = \"vllm\"\nprogram = \"/opt/vllm\"",
                1,
            );

        let error = parse_config(&input).unwrap_err().to_string();

        assert!(error.contains("model `minimal`"));
        assert!(error.contains("runtime `worker`"));
        assert!(error.contains("llama-cpp"));
        assert!(error.contains("vllm"));
    }

    #[test]
    fn rejects_near_miss_explicit_backend_kind_names() {
        for invalid in ["llama_cpp", "llamacpp", "NInfer", "n-infer", "unknown"] {
            let input = minimal_config(&format!(r#"backend_kind = "{invalid}""#));
            let error = parse_config(&input).unwrap_err().to_string();
            assert!(
                error.contains(invalid),
                "error should name invalid kind {invalid}: {error}"
            );
        }
    }

    #[test]
    fn legacy_backend_paths_become_default_and_model_specific_programs() {
        let input = minimal_config("llama_cpp_dir = \"/opt/model-llama\"")
            .replacen(
                "llama_cpp_dir = \"/tmp/llama.cpp\"",
                "llama_cpp_dir = \"/opt/default-llama\"\nvllm_bin = \"/opt/vllm\"\nninfer_bin = \"/opt/ninfer\"",
                1,
            );
        let config = parse_config(&input).unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(
            config.backends["llama-cpp"].program,
            PathBuf::from("/opt/default-llama/build/bin/llama-server")
        );
        assert_eq!(config.backends["vllm"].program, PathBuf::from("/opt/vllm"));
        assert_eq!(
            config.backends["ninfer"].program,
            PathBuf::from("/opt/ninfer")
        );
        assert_eq!(
            config.backend_program(model).unwrap(),
            Path::new("/opt/model-llama/build/bin/llama-server")
        );
    }

    #[test]
    fn legacy_model_directory_becomes_a_synthetic_named_runtime() {
        let config = parse_config(&minimal_config("llama_cpp_dir = \"/opt/model-llama\"")).unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(model.backend_runtime, "legacy-model-llama-cpp-minimal");
        assert_eq!(
            config.backends["legacy-model-llama-cpp-minimal"].program,
            PathBuf::from("/opt/model-llama/build/bin/llama-server")
        );
        assert_eq!(
            config.backend_program(model).unwrap(),
            Path::new("/opt/model-llama/build/bin/llama-server")
        );
    }

    #[test]
    fn legacy_model_directory_conflicts_with_explicit_runtime() {
        let input = minimal_config(
            "llama_cpp_dir = \"/opt/model-llama\"\nbackend_runtime = \"worker\"",
        )
        .replacen(
            "model_dir = \"/tmp/models\"",
            "model_dir = \"/tmp/models\"\n\n[backends.worker]\nkind = \"llama-cpp\"\nprogram = \"/opt/worker\"",
            1,
        );

        let error = parse_config(&input).unwrap_err().to_string();

        assert!(error.contains("model `minimal`"));
        assert!(error.contains("cannot set both"));
        assert!(error.contains("backend_runtime"));
        assert!(error.contains("llama_cpp_dir"));
    }

    #[test]
    fn parses_explicit_ninfer_backend_kind_and_binary() {
        let config = parse_config(&minimal_config_with_settings(
            r#"ninfer_bin = "/opt/ninfer/ninfer-serve""#,
            r#"backend_kind = "ninfer""#,
        ))
        .unwrap();

        assert_eq!(config.models[0].backend_kind(), BackendKind::NInfer);
        assert_eq!(
            config.backends["ninfer"].program,
            PathBuf::from("/opt/ninfer/ninfer-serve")
        );
    }

    #[test]
    fn parses_explicit_freetoken_backend_kind_and_default_runtime_id() {
        let input = minimal_config(r#"backend_kind = "freetoken""#)
            .replace("llama_cpp_dir = \"/tmp/llama.cpp\"\n", "")
            .replacen(
                "model_dir = \"/tmp/models\"",
                "model_dir = \"/tmp/models\"\n\n[backends.freetoken]\nkind = \"freetoken\"\nprogram = \"/opt/freetoken/bin/python\"",
                1,
            );

        let config = parse_config(&input).unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(model.backend_kind(), BackendKind::FreeToken);
        assert_eq!(model.backend_runtime, "freetoken");
        assert_eq!(config.backends["freetoken"].kind, BackendKind::FreeToken);
        assert_eq!(
            config.backend_program(model).unwrap(),
            Path::new("/opt/freetoken/bin/python")
        );
        assert!(config.settings.prompt_cache);
        assert!(!config.prompt_cache_enabled(model));
    }

    #[test]
    fn legacy_backend_labels_keep_their_previous_kind() {
        assert_eq!(
            model_with_backend("raw llama.cpp").backend_kind(),
            BackendKind::LlamaCpp
        );
        assert_eq!(
            model_with_backend("vllm-nightly").backend_kind(),
            BackendKind::Vllm
        );
    }

    #[test]
    fn parses_all_explicit_backend_kind_names() {
        for (backend, backend_kind, expected) in [
            ("vllm-nightly", "llama-cpp", BackendKind::LlamaCpp),
            ("raw llama.cpp", "vllm", BackendKind::Vllm),
            ("raw llama.cpp", "ninfer", BackendKind::NInfer),
        ] {
            let input = minimal_config(&format!(r#"backend_kind = "{backend_kind}""#)).replacen(
                r#"backend = "raw llama.cpp""#,
                &format!(r#"backend = "{backend}""#),
                1,
            );
            let config = parse_config(&input).unwrap();

            assert_eq!(config.models[0].backend_kind(), expected);
        }
    }

    #[test]
    fn defaults_ninfer_binary_when_omitted() {
        let config = parse_config(&minimal_config("")).unwrap();

        assert_eq!(
            config.backends["ninfer"].program,
            PathBuf::from("ninfer-serve")
        );
    }

    #[test]
    fn minimal_model_config_uses_routing_metadata_defaults() {
        let config = parse_config(&minimal_config("")).unwrap();
        let model = config.model("minimal").unwrap();

        assert!(model.traits.is_empty());
        assert!(model.capabilities.is_empty());
        assert_eq!(model.routing_status, "manual");
        assert!(model.preferred_roles.is_empty());
        assert!(model.task_horizons.is_empty());
        assert!(model.architecture.is_empty());
        assert_eq!(model.active_parameters_b, None);
        assert_eq!(model.speed_tier, "unknown");
    }

    #[test]
    fn model_display_name_is_explicit_with_key_fallback() {
        let explicit = parse_config(&minimal_config(
            r#"display_name = "Example Model · Q4 · 4K""#,
        ))
        .unwrap();
        assert_eq!(
            explicit.model("minimal").unwrap().display_name,
            "Example Model · Q4 · 4K"
        );

        let compatible = parse_config(&minimal_config("")).unwrap();
        assert_eq!(compatible.model("minimal").unwrap().display_name, "minimal");
    }

    #[test]
    fn parses_optional_served_model_id_without_changing_legacy_default() {
        let explicit =
            parse_config(&minimal_config(r#"served_model_id = "inference-brain""#)).unwrap();
        assert_eq!(
            explicit
                .model("minimal")
                .unwrap()
                .served_model_id
                .as_deref(),
            Some("inference-brain")
        );

        let compatible = parse_config(&minimal_config("")).unwrap();
        assert_eq!(compatible.model("minimal").unwrap().served_model_id, None);
    }

    #[test]
    fn parses_optional_mmproj_and_resolves_it_under_model_dir() {
        let config = parse_config(&minimal_config(r#"mmproj = "vision/mmproj-F16.gguf""#)).unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(
            model.mmproj_path(&config.settings.model_dir),
            Some(PathBuf::from("/tmp/models/vision/mmproj-F16.gguf"))
        );
    }

    #[test]
    fn reports_missing_configured_mmproj_files() {
        let config = parse_config(&minimal_config(
            r#"mmproj = "definitely-missing/mmproj.gguf""#,
        ))
        .unwrap();

        let missing = config.missing_mmproj_files();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].0, "minimal");
        assert_eq!(
            missing[0].1,
            PathBuf::from("/tmp/models/definitely-missing/mmproj.gguf")
        );
    }

    #[test]
    fn parses_valid_routing_metadata() {
        let config = parse_config(&minimal_config(
            r#"
traits = ["high-throughput", "uncensored"]
capabilities = ["coding", "security-audit"]
routing_status = "qualified"
preferred_roles = ["implementer", "audit"]
task_horizons = ["medium", "long"]
architecture = "dense"
active_parameters_b = 27
speed_tier = "very-fast"
"#,
        ))
        .unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(model.traits, ["high-throughput", "uncensored"]);
        assert_eq!(model.capabilities, ["coding", "security-audit"]);
        assert_eq!(model.routing_status, "qualified");
        assert_eq!(model.preferred_roles, ["implementer", "audit"]);
        assert_eq!(model.task_horizons, ["medium", "long"]);
        assert_eq!(model.architecture, "dense");
        assert_eq!(model.active_parameters_b, Some(27));
        assert_eq!(model.speed_tier, "very-fast");
    }

    #[test]
    fn rejects_invalid_routing_status() {
        let error = parse_config(&minimal_config(r#"routing_status = "automatic""#))
            .unwrap_err()
            .to_string();

        assert!(error.contains("routing_status"));
        assert!(error.contains("qualified|experimental|manual|disabled"));
    }

    #[test]
    fn rejects_non_normalized_routing_list_token() {
        let error = parse_config(&minimal_config(r#"capabilities = ["Security_Audit"]"#))
            .unwrap_err()
            .to_string();

        assert!(error.contains("capabilities"));
        assert!(error.contains("[a-z0-9]+(?:-[a-z0-9]+)*"));
    }

    #[test]
    fn rejects_duplicate_routing_list_token() {
        let error = parse_config(&minimal_config(r#"traits = ["fast", "fast"]"#))
            .unwrap_err()
            .to_string();

        assert!(error.contains("duplicate traits token `fast`"));
    }

    #[test]
    fn rejects_zero_active_parameters() {
        let error = parse_config(&minimal_config("active_parameters_b = 0"))
            .unwrap_err()
            .to_string();

        assert!(error.contains("active_parameters_b must be greater than zero"));
    }

    #[test]
    fn rejects_unknown_task_horizon() {
        let error = parse_config(&minimal_config(r#"task_horizons = ["medum"]"#))
            .unwrap_err()
            .to_string();

        assert!(error.contains("task_horizons"));
        assert!(error.contains("short|medium|long"));
    }

    #[test]
    fn rejects_unknown_speed_tier() {
        let error = parse_config(&minimal_config(r#"speed_tier = "fas""#))
            .unwrap_err()
            .to_string();

        assert!(error.contains("speed_tier"));
        assert!(error.contains("unknown|slow|medium|fast|very-fast"));
    }

    #[test]
    fn rejects_non_normalized_architecture() {
        let error = parse_config(&minimal_config(r#"architecture = "Sparse_MoE""#))
            .unwrap_err()
            .to_string();

        assert!(error.contains("architecture"));
        assert!(error.contains("[a-z0-9]+(?:-[a-z0-9]+)*"));
    }

    #[test]
    fn qualified_model_requires_capability_and_preferred_role() {
        let error = parse_config(&minimal_config(
            r#"
routing_status = "qualified"
capabilities = ["coding"]
"#,
        ))
        .unwrap_err()
        .to_string();

        assert!(error.contains("qualified routing requires"));
        assert!(error.contains("preferred_roles"));
    }

    #[test]
    fn parses_default_model_and_models() {
        let config = parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        assert_eq!(config.settings.default_model, "llama-test");
        assert_eq!(config.settings.default_port, Port::from(8081));
        assert_eq!(config.models.len(), 4);
        assert_eq!(config.model("test.gguf").unwrap().key, "llama-test");
        assert_eq!(config.model("test").unwrap().key, "llama-test");
        assert_eq!(config.default_model().unwrap().file, "test.gguf");
        assert_eq!(config.default_model().unwrap().context, 153600);
    }

    #[test]
    fn parses_arrays_with_json_like_strings() {
        let input = minimal_config("").replace(
            "args = []",
            r#"args = ["--chat-template-kwargs", '{"preserve_thinking":true}']"#,
        );
        let config = parse_config(&input).unwrap();
        let model = config.model("minimal").unwrap();
        assert!(
            model
                .args
                .iter()
                .any(|arg| arg == "{\"preserve_thinking\":true}")
        );
        assert!(model.args.iter().any(|arg| arg == "--chat-template-kwargs"));
    }

    #[test]
    fn rejects_missing_default_model() {
        let mut input = minimal_config("");
        input = input.replace(
            "default_model = \"minimal\"",
            "default_model = \"missing-model\"",
        );

        let error = parse_config(&input).unwrap_err().to_string();

        assert!(error.contains("default model not configured"));
    }

    #[test]
    fn resolves_model_by_path_filename_and_stem() {
        let input =
            minimal_config("").replace("file = \"minimal.gguf\"", "file = \"subdir/weights.gguf\"");
        let config = parse_config(&input).unwrap();

        assert_eq!(config.model("/tmp/weights.gguf").unwrap().key, "minimal");
        assert_eq!(config.model("weights").unwrap().key, "minimal");
    }

    #[test]
    fn parses_distinct_runtime_kinds_in_a_mixed_catalog() {
        let config = parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        for (key, kind) in [
            ("llama-test", BackendKind::LlamaCpp),
            ("ninfer-test", BackendKind::NInfer),
            ("vllm-test", BackendKind::Vllm),
            ("freetoken-test", BackendKind::FreeToken),
        ] {
            let model = config.model(key).unwrap();
            assert_eq!(model.backend_kind(), kind, "{key}");
            assert_eq!(config.backend_runtime(model).unwrap().kind, kind, "{key}");
        }
        assert_eq!(config.model("example/model").unwrap().key, "vllm-test");
    }

    #[test]
    fn error_text_is_unchanged() {
        let text = |value: &str| value.to_owned();
        let model = || text("m");
        let unknown = || ConfigError::UnknownModel {
            requested: text("x"),
        };
        let toml_error = toml::from_str::<toml::Table>("a = ").unwrap_err();
        let toml_text = toml_error.to_string();
        let cases = [
            (ConfigError::from(toml_error), toml_text.as_str()),
            (
                ConfigError::SettingsReadinessTimeout,
                "settings readiness_timeout_ms must be greater than zero",
            ),
            (
                ConfigError::ModelReadinessTimeout { model: model() },
                "model `m` readiness_timeout_ms must be greater than zero",
            ),
            (
                ConfigError::SettingsGatewayBodyLimit,
                "settings gateway_max_body_mib must be greater than zero",
            ),
            (
                ConfigError::RuntimeAndLegacyDirectory { model: model() },
                "model `m` cannot set both backend_runtime and legacy llama_cpp_dir",
            ),
            (
                ConfigError::LegacyDirectoryBackend {
                    model: model(),
                    kind: BackendKind::Vllm,
                },
                "model `m` uses legacy llama_cpp_dir with backend kind `vllm`",
            ),
            (
                ConfigError::LegacyDirectoryConflict {
                    model: model(),
                    runtime: text("r"),
                },
                "model `m` legacy llama_cpp_dir conflicts with backend runtime `r`",
            ),
            (
                ConfigError::UnknownPreset {
                    setting: "default_preset",
                    preset: text("p"),
                },
                "settings.default_preset references unknown preset `p`",
            ),
            (
                ConfigError::DuplicateHookName { name: text("h") },
                "settings.pre_start_hooks name `h` is used more than once",
            ),
            (
                ConfigError::HookSkipsUnknownModel {
                    hook: text("h"),
                    model: model(),
                },
                "settings.pre_start_hooks `h` skip_models references unknown model key `m`",
            ),
            (ConfigError::EmptyModelKey, "model key must not be empty"),
            (
                ConfigError::DuplicateModelKey { key: model() },
                "duplicate model key `m`",
            ),
            (
                ConfigError::IdentityCollision {
                    name: text("a"),
                    previous: text("p"),
                    key: model(),
                },
                "model name collision `a` between `p` and `m`; a key, an alias and a role name \
                 name one model, and a served model id of one row is the name a family shares \
                 (R-M3-59)",
            ),
            (
                ConfigError::SharedServedModelId {
                    id: text("f"),
                    rows: 3,
                },
                "served model id `f` names 3 models: it is a family name and names no single \
                 model; name a key or an alias",
            ),
            (
                ConfigError::RoleNameCollision {
                    role: text("coder"),
                    requested: text("r"),
                    owner: model(),
                },
                "role name collision `coder`: the role names model `r`, and model `m` has that \
                 name; a role name must name one model",
            ),
            (
                ConfigError::MissingRuntimeForKind {
                    model: model(),
                    runtime: text("r"),
                    kind: BackendKind::NInfer,
                },
                "model `m` references missing backend runtime `r` for kind `ninfer`",
            ),
            (
                ConfigError::RuntimeKindMismatch {
                    model: model(),
                    model_kind: BackendKind::LlamaCpp,
                    runtime: text("r"),
                    runtime_kind: BackendKind::Vllm,
                },
                "model `m` backend kind `llama-cpp` does not match runtime `r` kind `vllm`",
            ),
            (
                ConfigError::RoutingStatus {
                    model: model(),
                    got: text("auto"),
                },
                "model `m` routing_status must be one of qualified|experimental|manual|disabled, got `auto`",
            ),
            (
                ConfigError::RoutingToken {
                    model: model(),
                    field: "traits",
                    token: text("Bad"),
                },
                "model `m` traits token `Bad` must match normalized lowercase token syntax [a-z0-9]+(?:-[a-z0-9]+)*",
            ),
            (
                ConfigError::DuplicateRoutingToken {
                    model: model(),
                    field: "traits",
                    token: text("fast"),
                },
                "model `m` has duplicate traits token `fast`",
            ),
            (
                ConfigError::TaskHorizon {
                    model: model(),
                    token: text("medum"),
                },
                "model `m` task_horizons token `medum` must be one of short|medium|long",
            ),
            (
                ConfigError::SpeedTier {
                    model: model(),
                    got: text("fas"),
                },
                "model `m` speed_tier must be one of unknown|slow|medium|fast|very-fast, got `fas`",
            ),
            (
                ConfigError::Architecture {
                    model: model(),
                    got: text("Moe"),
                },
                "model `m` architecture `Moe` must be empty or match normalized lowercase token syntax [a-z0-9]+(?:-[a-z0-9]+)*",
            ),
            (
                ConfigError::ActiveParametersZero { model: model() },
                "model `m` active_parameters_b must be greater than zero",
            ),
            (
                ConfigError::QualifiedWithoutRouting { model: model() },
                "model `m` qualified routing requires at least one capability and preferred_roles entry",
            ),
            (
                ConfigError::EnvEntry { entry: text("A") },
                "expected env entry KEY=VALUE, got `A`",
            ),
            (
                ConfigError::EnvKeyEmpty { entry: text("=v") },
                "expected non-empty env key in `=v`",
            ),
            (
                ConfigError::EnvKeyUnsupported { key: text("A-B") },
                "unsupported env key `A-B`",
            ),
            (unknown(), "unknown model: x"),
            (
                ConfigError::AmbiguousModel {
                    requested: text("x"),
                    candidates: vec![text("a"), text("b")],
                },
                "ambiguous model `x`; use an exact model key: a, b",
            ),
            (
                ConfigError::DefaultModel {
                    model: text("d"),
                    source: Box::new(unknown()),
                },
                "default model not configured: d: unknown model: x",
            ),
            (
                ConfigError::FallbackModel {
                    source: Box::new(unknown()),
                },
                "fallback model not configured: unknown model: x",
            ),
            (
                ConfigError::ApprovalModel {
                    model: text("a"),
                    source: Box::new(unknown()),
                },
                "approval model not configured: a: unknown model: x",
            ),
            (
                ConfigError::MissingBackendRuntime {
                    model: model(),
                    runtime: text("r"),
                },
                "model `m` references missing backend runtime `r`",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn a_hook_error_keeps_its_text_and_a_lookup_error_keeps_its_cause() {
        let hook = HookError::Name { name: "x y".into() };
        assert_eq!(
            ConfigError::from(hook).to_string(),
            "pre_start_hooks name `x y` must be non-empty ASCII letters, digits, `-`, `_` or `.`"
        );
        let error = ConfigError::FallbackModel {
            source: Box::new(ConfigError::UnknownModel {
                requested: "x".into(),
            }),
        };
        assert!(std::error::Error::source(&error).is_some());
    }
}

#[cfg(test)]
mod backend_scope_tests;
#[cfg(all(test, unix))]
mod default_cache_dirs_tests;
#[cfg(test)]
mod gateway_loaded_tests;
#[cfg(test)]
mod gateway_routing_tests;
#[cfg(test)]
mod gateway_tests;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod load_last_model_tests;
#[cfg(test)]
mod migrate_tests;
#[cfg(test)]
mod mode_profile_tests;
#[cfg(test)]
mod performance_hold_tests;
#[cfg(test)]
mod schema_v2_tests;
