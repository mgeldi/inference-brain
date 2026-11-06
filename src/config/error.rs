//! Why a catalog could not be parsed, validated or loaded. The `Display` text of each variant
//! is the message the string errors had before they were typed; `error_text_is_unchanged` in
//! `config` and `host_config` pins it.
use super::pre_start_hook::HookError;
use super::runtime_mode_profile::built_in_names;
use super::schema_v2::SlotPolicy;
use crate::backend_kind::BackendKind;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ConfigError {
    // The catalog document (`config::parse_config`).
    /// The catalog is not valid TOML for the schema; the text is the parser's.
    #[error(transparent)]
    Toml(Box<toml::de::Error>),
    #[error(transparent)]
    Hook(#[from] HookError),
    #[error("settings readiness_timeout_ms must be greater than zero")]
    SettingsReadinessTimeout,
    #[error("model `{model}` readiness_timeout_ms must be greater than zero")]
    ModelReadinessTimeout { model: String },
    #[error("settings gateway_max_body_mib must be greater than zero")]
    SettingsGatewayBodyLimit,
    #[error("settings gateway_switch_deadline_secs must be greater than zero")]
    SettingsGatewaySwitchDeadline,
    #[error("settings.gateway_auth is `{value}`, not `token` or `off`")]
    SettingsGatewayAuth { value: String },
    #[error("settings.gateway_routing is `{value}`, not `route`, `fixed` or `loaded`")]
    SettingsGatewayRouting { value: String },
    #[error("settings.gateway_allowed_hosts holds an empty name")]
    SettingsGatewayAllowedHosts,
    #[error("model `{model}` cannot set both backend_runtime and legacy llama_cpp_dir")]
    RuntimeAndLegacyDirectory { model: String },
    #[error(
        "model `{model}` uses legacy llama_cpp_dir with backend kind `{}`",
        .kind.as_str()
    )]
    LegacyDirectoryBackend { model: String, kind: BackendKind },
    #[error("model `{model}` legacy llama_cpp_dir conflicts with backend runtime `{runtime}`")]
    LegacyDirectoryConflict { model: String, runtime: String },
    #[error("settings.{setting} references unknown preset `{preset}`")]
    UnknownPreset {
        setting: &'static str,
        preset: String,
    },
    #[error("settings.pre_start_hooks name `{name}` is used more than once")]
    DuplicateHookName { name: String },
    #[error("settings.pre_start_hooks `{hook}` skip_models references unknown model key `{model}`")]
    HookSkipsUnknownModel { hook: String, model: String },
    #[error("model key must not be empty")]
    EmptyModelKey,
    #[error("duplicate model key `{key}`")]
    DuplicateModelKey { key: String },
    #[error(
        "model name collision `{name}` between `{previous}` and `{key}`; a key, an alias and a \
         role name name one model, and a served model id of one row is the name a family shares \
         (R-M3-59)"
    )]
    IdentityCollision {
        name: String,
        previous: String,
        key: String,
    },
    #[error(
        "served model id `{id}` names {rows} models: it is a family name and names no single \
         model; name a key or an alias"
    )]
    SharedServedModelId { id: String, rows: usize },
    #[error(
        "role name collision `{role}`: the role names model `{requested}`, and model `{owner}` \
         has that name; a role name must name one model"
    )]
    RoleNameCollision {
        role: String,
        requested: String,
        owner: String,
    },
    #[error(
        "role `{role}` is named like its own model `{model}`: a key, an alias and a served model \
         id are the model's own names, and a name the model owns routes to the model and never to \
         the role, so a role that asks a mode loses it silently; a role name must name the job, not \
         repeat a name of the model it names"
    )]
    RoleNamesItsOwnModel { role: String, model: String },
    #[error(
        "model `{model}` references missing backend runtime `{runtime}` for kind `{}`",
        .kind.as_str()
    )]
    MissingRuntimeForKind {
        model: String,
        runtime: String,
        kind: BackendKind,
    },
    #[error(
        "model `{model}` backend kind `{}` does not match runtime `{runtime}` kind `{}`",
        .model_kind.as_str(),
        .runtime_kind.as_str()
    )]
    RuntimeKindMismatch {
        model: String,
        model_kind: BackendKind,
        runtime: String,
        runtime_kind: BackendKind,
    },
    #[error(
        "model `{model}` routing_status must be one of qualified|experimental|manual|disabled, got `{got}`"
    )]
    RoutingStatus { model: String, got: String },
    #[error(
        "model `{model}` {field} token `{token}` must match normalized lowercase token syntax [a-z0-9]+(?:-[a-z0-9]+)*"
    )]
    RoutingToken {
        model: String,
        field: &'static str,
        token: String,
    },
    #[error("model `{model}` has duplicate {field} token `{token}`")]
    DuplicateRoutingToken {
        model: String,
        field: &'static str,
        token: String,
    },
    #[error("model `{model}` task_horizons token `{token}` must be one of short|medium|long")]
    TaskHorizon { model: String, token: String },
    #[error(
        "model `{model}` speed_tier must be one of unknown|slow|medium|fast|very-fast, got `{got}`"
    )]
    SpeedTier { model: String, got: String },
    #[error(
        "model `{model}` architecture `{got}` must be empty or match normalized lowercase token syntax [a-z0-9]+(?:-[a-z0-9]+)*"
    )]
    Architecture { model: String, got: String },
    #[error("model `{model}` active_parameters_b must be greater than zero")]
    ActiveParametersZero { model: String },
    // The archived state of a row and its recorded origin (`config::archive`).
    #[error(
        "model `{model}` is archived: its card is kept and its data was deleted, so it starts \
         nothing; unarchive it once its file is there again"
    )]
    ModelArchived { model: String },
    #[error(
        "default model `{model}` is archived: an archived row keeps its card as a reference and \
         starts nothing, so it cannot be the model the catalog starts"
    )]
    DefaultModelArchived { model: String },
    #[error(
        "fallback model `{model}` is archived: an archived row keeps its card as a reference and \
         starts nothing, so it cannot be the model a failed start falls back to"
    )]
    FallbackModelArchived { model: String },
    #[error(
        "model `{key}` states {digests} `sha256` entries for {files} `files`: one digest per file, \
         or none"
    )]
    SourceDigestCount {
        key: String,
        files: usize,
        digests: usize,
    },
    #[error(
        "model `{key}` archived_at `{value}` is not a UTC RFC 3339 timestamp like \
         `2026-11-04T09:12:31Z`"
    )]
    ArchivedTimestamp { key: String, value: String },
    #[error(
        "model `{model}` qualified routing requires at least one capability and preferred_roles entry"
    )]
    QualifiedWithoutRouting { model: String },
    // The schema of the catalog file (`config::schema_v2`).
    #[error(
        "unsupported catalog schema {found}; this build reads `schema = 2`, and a v1 catalog has no `schema` key, so omit it"
    )]
    UnsupportedSchema { found: u32 },
    #[error(
        "a `[models.profile]` table needs `schema = 2` at the top of the catalog; a file without `schema` is the v1 form"
    )]
    ProfileInV1File,
    #[error("model `{key}` sets both `context` and `profile.context_per_slot`; use one of them")]
    ContextAndProfileContext { key: String },
    #[error(
        "model `{key}` has no `context` (a schema 2 row may state `context_per_slot` in `[models.profile]` instead)"
    )]
    MissingContext { key: String },
    #[error(
        "model `{key}`: `profile.context_per_slot` times `profile.slots` does not fit a context length"
    )]
    ProfileContextOverflow { key: String },
    #[error("model `{key}`: `profile.slots` must be at least 1")]
    ProfileSlotsZero { key: String },
    #[error(
        "model `{key}`: backend `{}` cannot do slot_policy `{}`",
        .kind.as_str(),
        .policy.as_str()
    )]
    SlotPolicyUnsupported {
        key: String,
        policy: SlotPolicy,
        kind: BackendKind,
    },
    // A row's typed profile that its engine cannot launch (`launch::resolve::check_profile`): the
    // text names the model, the engine and the knob or the rule.
    #[error("{reason}")]
    TypedProfile { reason: String },
    #[error(
        "{source}hint: `schema` is a top-level key; write it above the first table, not under `[settings]` or a row"
    )]
    SchemaBelowTable {
        #[source]
        source: Box<toml::de::Error>,
    },
    #[error(
        "{source}hint: a key of the row itself (`args`, `context`, ...) goes above `[models.profile]`; every key written below that header belongs to the profile"
    )]
    KeyBelowProfile {
        #[source]
        source: Box<toml::de::Error>,
    },
    // The runtime mode profiles a catalog declares as data (`config::runtime_mode_profile`, T-096).
    #[error(
        "runtime mode profile `{profile}` is a built-in name, case aside: {names} are this build's \
         tables, so a profile of the catalog has a name of its own",
        names = built_in_names()
    )]
    ModeProfileBuiltInName { profile: String },
    #[error("runtime mode profile `{profile}`: {source}")]
    ModeProfileName {
        profile: String,
        #[source]
        source: crate::ident::IdentError,
    },
    #[error(
        "runtime mode profile `{profile}` declares no mode: it needs at least one \
         `[[runtime_mode_profiles.{profile}.modes]]` row"
    )]
    ModeProfileNoModes { profile: String },
    #[error("runtime mode profile `{profile}` declares the mode `{mode}` twice: one row per mode")]
    ModeProfileDuplicateMode { profile: String, mode: String },
    /// A row's `label` is the name the launch reports, so it names the row itself or a row of the
    /// same profile that launches the same: `reason` says which of the two it fails.
    #[error("runtime mode profile `{profile}` mode `{mode}`: `label` `{label}` {reason}")]
    ModeProfileLabel {
        profile: String,
        mode: String,
        label: String,
        reason: &'static str,
    },
    /// One field of one row of one profile: the `problem` names the key, the value the file wrote
    /// and what the field takes, so that the variant stays as small as the catalog's other
    /// three-word refusals (`clippy::result_large_err` is denied crate-wide).
    #[error("runtime mode profile `{profile}` mode `{mode}`: {problem}")]
    ModeProfileValue {
        profile: String,
        mode: String,
        problem: String,
    },
    #[error(
        "model `{model}` runtime_mode_profile `{profile}` is no built-in profile and no profile of \
         the catalog; the names are: {available}"
    )]
    UnknownModeProfile {
        model: String,
        profile: String,
        available: String,
    },
    #[error(
        "runtime mode profile `{profile}` is declared by the catalog too: a profile of the user \
         catalog adds a name and overrides no profile of the catalog"
    )]
    ModeProfileOverride { profile: String },
    // Roles and the user catalog (`config::roles`, `host_config`).
    #[error("invalid role `{name}`: {source}")]
    RoleName {
        name: String,
        #[source]
        source: crate::ident::IdentError,
    },
    #[error("role `{role}` names model `{model}`, which the catalog does not have")]
    RoleModelMissing { role: String, model: String },
    #[error("role `{role}` asks model `{model}` for mode `{mode}`, which it does not support")]
    RoleModeUnsupported {
        role: String,
        model: String,
        mode: String,
    },
    #[error("user catalog {}: {source}", .path.display())]
    UserCatalog {
        path: PathBuf,
        #[source]
        source: Box<ConfigError>,
    },
    #[error("expected env entry KEY=VALUE, got `{entry}`")]
    EnvEntry { entry: String },
    #[error("expected non-empty env key in `{entry}`")]
    EnvKeyEmpty { entry: String },
    #[error("unsupported env key `{key}`")]
    EnvKeyUnsupported { key: String },

    // Looking things up in a parsed catalog.
    #[error("unknown model: {requested}")]
    UnknownModel { requested: String },
    #[error(
        "ambiguous model `{requested}`; use an exact model key: {}",
        .candidates.join(", ")
    )]
    AmbiguousModel {
        requested: String,
        candidates: Vec<String>,
    },
    #[error("default model not configured: {model}: {source}")]
    DefaultModel {
        model: String,
        #[source]
        source: Box<ConfigError>,
    },
    #[error("fallback model not configured: {source}")]
    FallbackModel {
        #[source]
        source: Box<ConfigError>,
    },
    #[error("approval model not configured: {model}: {source}")]
    ApprovalModel {
        model: String,
        #[source]
        source: Box<ConfigError>,
    },
    #[error("model `{model}` references missing backend runtime `{runtime}`")]
    MissingBackendRuntime { model: String, runtime: String },

    // Loading the catalog and its local overlay from disk (`host_config`).
    #[error("config path has no parent: {}", .path.display())]
    NoParent { path: PathBuf },
    #[error("read {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("parse {}: {source}", .path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: Box<ConfigError>,
    },
    #[error("backend runtime ids `{first}` and `{second}` collide on environment key `{variable}`")]
    EnvironmentKeyCollision {
        first: String,
        second: String,
        variable: String,
    },
    #[error("{label} uses `~` but HOME is unavailable")]
    HomeUnavailable { label: String },
    #[error("unsupported named-user home path `{}` in {label}", .path.display())]
    NamedUserHome { path: PathBuf, label: String },
    #[error("inspect local config {}: {source}", .path.display())]
    InspectLocal {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("explicit local config does not exist: {}", .path.display())]
    ExplicitLocalMissing { path: PathBuf },
    #[error("read {}local config {}: {source}", qualifier(*.explicit), .path.display())]
    ReadLocal {
        path: PathBuf,
        explicit: bool,
        #[source]
        source: std::io::Error,
    },
    #[error("parse {}local config {}: {source}", qualifier(*.explicit), .path.display())]
    ParseLocal {
        path: PathBuf,
        explicit: bool,
        #[source]
        source: Box<toml::de::Error>,
    },
    #[error("local config path has no parent: {}", .path.display())]
    LocalNoParent { path: PathBuf },
    #[error("unknown backend runtime `{id}` in local config")]
    UnknownLocalRuntime { id: String },
    #[error("local backends.{id} must set program or runtime_dir")]
    EmptyLocalBackend { id: String },
    #[error("current_dir: {0}")]
    CurrentDirectory(#[source] std::io::Error),
    #[error("model `{model}` argument cannot expand model_dir because the path is not valid UTF-8")]
    ModelDirectoryNotUtf8 { model: String },
    #[error(
        "model `{model}` argument cannot expand config_dir because the path is not valid UTF-8"
    )]
    ConfigDirectoryNotUtf8 { model: String },
}

impl From<toml::de::Error> for ConfigError {
    fn from(error: toml::de::Error) -> Self {
        Self::Toml(Box::new(error))
    }
}

/// The words a local-overlay message puts before `local config` when the file was named
/// explicitly.
fn qualifier(explicit: bool) -> &'static str {
    if explicit { "explicit " } else { "" }
}
