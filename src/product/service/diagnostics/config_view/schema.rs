//! The shape of the catalog the configuration view keeps, key by key and level by level. A key
//! that is not named here is not in the package, at the top, in a table, in a row or in a table of
//! a row's profile; a key that is named has a [`Ty`], and a value that is not of its type does not
//! survive either. So a key the catalog gains tomorrow is a decision made here, and a credential
//! written under a name nobody listed — or into a field that has no business holding one — is
//! counted as a field left out and never copied.
//!
//! The types are as narrow as the documented field allows: a number, a flag, a word from a closed
//! list, an identifier, a short label, a list of those. Only what is text by nature — a path, a
//! program, an argument list, a URL — is `Text`, and that text goes through the scrubber
//! afterwards. Free text a person wrote (`hint`, `purpose`, `display_name`), references,
//! environments, hook URLs, host lists and directories are left out on purpose, see [`LEFT_OUT`].

/// A key of a table and what it may hold.
pub(super) type Field = (&'static str, Ty);

/// What a field may hold. A value of another type, or an identifier that is not one, is not kept.
#[derive(Clone, Copy, Debug)]
pub(super) enum Ty {
    /// A boolean.
    Bool,
    /// An integer.
    Int,
    /// A number, or text that spells one (`"0.80"`): the profile's decimal fields.
    Decimal,
    /// An identifier: letters, digits and `._:/+-`, no space, no `@`, no `?`, no `%`.
    Word,
    /// A short label that may hold spaces and `=,()` (`K=q8_0,V=q8_0`, `draft-mtp,ngram-mod`).
    Label,
    /// A comma-separated list of identifiers (`alias`).
    Csv,
    /// A path, kept as its last component.
    FileName,
    /// Text by nature (a path, a program, a URL, one argument); scrubbed afterwards.
    Text,
    /// One of the listed words; any other string is replaced.
    Closed(&'static [&'static str]),
    /// A list of the listed words.
    ClosedList(&'static [&'static str]),
    /// A list of identifiers.
    Words,
    /// A list of text (an argument list).
    Texts,
    /// An integer, or an identifier (`gpu_layers = "auto"`).
    IntOrWord,
    /// A label, or a table of these keys (`kv = { k = …, v = … }`).
    LabelOrTable(&'static [Field]),
    /// A table of exactly these keys.
    Table(&'static [Field]),
    /// A table of tables, named as the person chose, each of these keys.
    Named(&'static [Field]),
    /// An array of tables, each of these keys.
    Rows(&'static [Field]),
}

const BACKEND_KINDS: &[&str] = &[
    "llama-cpp",
    "vllm",
    "ninfer",
    "freetoken",
    "strata",
    "polystrata",
];

/// The top level of the catalog.
pub(super) const ROOT: [Field; 6] = [
    ("schema", Ty::Int),
    ("settings", Ty::Table(&SETTINGS)),
    ("backends", Ty::Named(&BACKENDS)),
    ("presets", Ty::Named(&PRESETS)),
    ("roles", Ty::Named(&ROLES)),
    ("models", Ty::Rows(&MODELS)),
];

/// `[settings]`.
pub(super) const SETTINGS: [Field; 23] = [
    ("default_model", Ty::Word),
    ("fallback_model", Ty::Word),
    ("default_preset", Ty::Word),
    ("default_port", Ty::Int),
    ("readiness_timeout_ms", Ty::Int),
    ("approval_model", Ty::Word),
    ("approval_preset", Ty::Word),
    ("approval_port", Ty::Int),
    ("model_dir", Ty::Text),
    ("prompt_cache", Ty::Bool),
    ("prompt_cache_timeout_ms", Ty::Int),
    ("prompt_cache_max_entries", Ty::Int),
    ("prompt_cache_max_bytes", Ty::Int),
    ("prompt_cache_writeback", Ty::Bool),
    ("gateway_max_body_mib", Ty::Int),
    ("gateway_switch_dwell_secs", Ty::Int),
    ("gateway_auth", Ty::Closed(&["token", "off"])),
    ("gateway_routing", Ty::Closed(&["route", "fixed", "loaded"])),
    ("gateway_switch_max_per_minute", Ty::Int),
    ("gateway_switch_deadline_secs", Ty::Int),
    (
        "recovery_on_unexpected_exit",
        Ty::Closed(&["stay_stopped", "fallback"]),
    ),
    ("performance_hold", Ty::Closed(&["best_effort", "required"])),
    ("load_last_model", Ty::Bool),
];

/// `[backends.<id>]`.
pub(super) const BACKENDS: [Field; 2] =
    [("kind", Ty::Closed(BACKEND_KINDS)), ("program", Ty::Text)];

/// `[presets.<name>]`.
pub(super) const PRESETS: [Field; 1] = [("args", Ty::Texts)];

/// `[roles.<name>]`.
pub(super) const ROLES: [Field; 2] = [("model", Ty::Word), ("mode", Ty::Word)];

/// `[[models]]`; `profile` is the table of typed knobs of a schema 2 row.
pub(super) const MODELS: [Field; 26] = [
    ("key", Ty::Word),
    ("file", Ty::Text),
    ("mmproj", Ty::FileName),
    ("alias", Ty::Csv),
    ("served_model_id", Ty::Word),
    ("context", Ty::Int),
    ("quant", Ty::Label),
    ("kv", Ty::Label),
    ("backend", Ty::Label),
    ("backend_kind", Ty::Closed(BACKEND_KINDS)),
    ("backend_runtime", Ty::Word),
    ("traits", Ty::Words),
    ("capabilities", Ty::Words),
    (
        "routing_status",
        Ty::Closed(&["qualified", "experimental", "manual", "disabled"]),
    ),
    ("preferred_roles", Ty::Words),
    (
        "task_horizons",
        Ty::ClosedList(&["short", "medium", "long"]),
    ),
    ("architecture", Ty::Word),
    ("active_parameters_b", Ty::Int),
    (
        "speed_tier",
        Ty::Closed(&["unknown", "slow", "medium", "fast", "very-fast"]),
    ),
    ("prompt_cache", Ty::Bool),
    ("runtime_mode_profile", Ty::Word),
    ("readiness_timeout_ms", Ty::Int),
    ("args", Ty::Texts),
    ("profile", Ty::Table(&PROFILE)),
    // The card of an archived model: the state, and where the file came from. A package that dropped
    // them would show a row whose weights are gone as a plain missing file.
    ("source", Ty::Table(&SOURCE)),
    ("archive", Ty::Table(&ARCHIVE)),
];

/// `[models.source]`: the origin a download recorded, kept so a card can be asked again.
pub(super) const SOURCE: [Field; 4] = [
    ("repo", Ty::Text),
    ("revision", Ty::Word),
    ("files", Ty::Texts),
    ("sha256", Ty::Texts),
];

/// `[models.archive]`: when the data went, in UTC, and how much it freed.
pub(super) const ARCHIVE: [Field; 2] = [("archived_at", Ty::Word), ("freed_bytes", Ty::Int)];

/// `[models.profile]`.
pub(super) const PROFILE: [Field; 14] = [
    ("context_per_slot", Ty::Int),
    ("slots", Ty::Int),
    (
        "slot_policy",
        Ty::Closed(&["split_evenly", "shared_pool", "replicated"]),
    ),
    ("kv_pool", Ty::IntOrWord),
    ("placement", Ty::Table(&PLACEMENT)),
    ("kv", Ty::LabelOrTable(&KV)),
    ("kv_resident", Ty::Int),
    ("speculative", Ty::Table(&SPECULATIVE)),
    ("reasoning", Ty::Table(&REASONING)),
    ("sampling", Ty::Table(&SAMPLING)),
    ("vision", Ty::Table(&VISION)),
    ("max_output_tokens", Ty::IntOrWord),
    ("prefill_chunk", Ty::Int),
    ("rope", Ty::Table(&ROPE)),
];

/// `[models.profile.placement]`.
pub(super) const PLACEMENT: [Field; 4] = [
    ("mode", Ty::Closed(&["fit", "manual"])),
    ("gpu_layers", Ty::IntOrWord),
    ("moe_experts_in_ram", Ty::IntOrWord),
    ("offload_rules", Ty::Texts),
];

/// `[models.profile.kv]`, the table form of `kv`.
pub(super) const KV: [Field; 2] = [("k", Ty::Label), ("v", Ty::Label)];

/// `[models.profile.speculative]`.
pub(super) const SPECULATIVE: [Field; 8] = [
    ("mode", Ty::Label),
    ("depth", Ty::Int),
    ("depth_min", Ty::Int),
    ("p_min", Ty::Decimal),
    ("model", Ty::Text),
    ("ngram_match", Ty::Int),
    ("ngram_min", Ty::Int),
    ("ngram_max", Ty::Int),
];

/// `[models.profile.reasoning]`.
pub(super) const REASONING: [Field; 3] = [
    ("mode", Ty::Label),
    ("budget", Ty::IntOrWord),
    ("preserve", Ty::Bool),
];

/// `[models.profile.sampling]`.
pub(super) const SAMPLING: [Field; 8] = [
    ("preset", Ty::Word),
    ("temperature", Ty::Decimal),
    ("top_p", Ty::Decimal),
    ("top_k", Ty::Decimal),
    ("min_p", Ty::Decimal),
    ("repeat_penalty", Ty::Decimal),
    ("presence_penalty", Ty::Decimal),
    ("frequency_penalty", Ty::Decimal),
];

/// `[models.profile.vision]`.
pub(super) const VISION: [Field; 1] = [("projector", Ty::Closed(&["auto", "off"]))];

/// `[models.profile.rope]`.
pub(super) const ROPE: [Field; 3] = [
    ("scaling", Ty::Closed(&["off", "linear", "yarn"])),
    ("scale", Ty::Decimal),
    ("original_context", Ty::Int),
];

/// Documented keys the package leaves out on purpose: free text a person wrote, references,
/// environments, hook URLs, host lists and directories.
#[cfg(test)]
pub(super) const LEFT_OUT: [&str; 13] = [
    "display_name",
    "purpose",
    "hint",
    "model_ref",
    "env",
    "llama_cpp_dir",
    "vllm_bin",
    "ninfer_bin",
    "runtime_dir",
    "prompt_cache_dir",
    "prompt_cache_stage_dir",
    "gateway_allowed_hosts",
    "pre_start_hooks",
];

/// The fields of a table of the catalog by its heading in `docs/configuration.md`.
#[cfg(test)]
pub(super) fn fields_of(table: &str) -> &'static [Field] {
    match table {
        "settings" => &SETTINGS,
        "backends" => &BACKENDS,
        "presets" => &PRESETS,
        "roles" => &ROLES,
        "models" => &MODELS,
        "profile" => &PROFILE,
        "placement" => &PLACEMENT,
        "speculative" => &SPECULATIVE,
        "reasoning" => &REASONING,
        "sampling" => &SAMPLING,
        "vision" => &VISION,
        "rope" => &ROPE,
        _ => &[],
    }
}

/// Whether the package has decided about `key` of the table `table`: it keeps it or leaves it out
/// on purpose. The starter catalog is held to this by a test, so a key added to it is a decision.
#[cfg(test)]
pub(super) fn is_decided(table: &str, key: &str) -> bool {
    fields_of(table).iter().any(|(name, _)| *name == key) || LEFT_OUT.contains(&key)
}
