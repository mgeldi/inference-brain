//! What each backend kind declares about itself: readiness and shutdown contracts, slot and
//! prompt-cache support, artifact policy and telemetry, and the fields of the request the engine
//! reads for itself (R-13). One table per kind (a `const` named `<KIND>_CAPABILITIES`), gathered
//! with the rest of the kind's record in the `<KIND>_SPEC` static below it ([`EngineSpec`]);
//! [`BackendKind::capabilities`] reads `spec().caps`, so a call site asks the kind instead of
//! branching on it.

use super::BackendKind;
use super::artifacts;
use super::engine::{
    EngineFamily, EngineSpec, HostPolicy, LaunchHooks, ListenSpec, LogMarkers, ReadinessSpec,
    RequestLogFlags, SlotCacheFlags,
};
use super::fit_rules::{
    FIT_FREETOKEN, FIT_LLAMA_CPP, FIT_NINFER, FIT_POLYSTRATA, FIT_STRATA, FIT_VLLM, FitRule,
};
use super::kernel_jit::{FREETOKEN_JIT, KernelJit};
use super::knobs::{Knob, KnobDecl, KvEngineRules, RowKey, ValueRule};
use super::profile::{
    EngineProfile, FREETOKEN_PROFILE, LLAMA_CPP_PROFILE, NINFER_PROFILE, POLYSTRATA_PROFILE,
    STRATA_PROFILE, VLLM_PROFILE,
};
pub(crate) use super::telemetry::{TelemetryGap, TelemetryStrategy};
// The tests of the engine builds name the features by their old home.
#[cfg(test)]
pub(crate) use super::llama_cpp_knobs::{KV_TURBO, LOAD_MODE, MOE_EXPERT_CACHE};
use super::llama_cpp_knobs::{
    LLAMA_CPP_FEATURES, LLAMA_CPP_FILE_RULES, LLAMA_CPP_KNOBS, LLAMA_CPP_KV_RULES,
    LLAMA_CPP_KV_TYPES, LLAMA_CPP_RULES,
};
use super::ninfer_knobs::{NINFER_KNOBS, NINFER_KV_TYPES, NINFER_RULES};
use super::polystrata_knobs::{
    POLYSTRATA_FEATURES, POLYSTRATA_KNOBS, POLYSTRATA_RESERVED, POLYSTRATA_RULES,
};
use super::strata_knobs::{
    POLY_VARIANT, STRATA_FEATURES, STRATA_KNOBS, STRATA_KV_TYPES, STRATA_QUALIFIED_VERSIONS,
    STRATA_RESERVED, STRATA_RULES,
};
use super::vision::VisionSwitch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HttpReadiness {
    pub path: &'static str,
    pub ready_marker: &'static str,
    pub required_json_fields: &'static [(&'static str, &'static str)],
    pub required_json_bool_fields: &'static [(&'static str, bool)],
    /// A wrapper can keep serving HTTP after its native model process exits.
    /// Keep observing its typed loaded flag after the initial startup succeeds.
    pub monitor_after_ready: bool,
    /// A timed-out restore request can keep running behind an HTTP wrapper.
    /// Before releasing cache readiness, require this endpoint to confirm idle.
    pub restore_idle: Option<HttpIdleProbe>,
    pub timeout: std::time::Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HttpIdleProbe {
    pub path: &'static str,
    pub required_json_bool_fields: &'static [(&'static str, bool)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpShutdown {
    pub path: &'static str,
    pub timeout: std::time::Duration,
    pub enabling_option: &'static str,
    pub success_field: &'static str,
    pub success_values: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactPolicy {
    RequiredFile,
    RequiredDirectory,
    DirectoryOrGguf,
    RemoteOrFile,
}

impl ArtifactPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RequiredFile | Self::RemoteOrFile => "file",
            Self::RequiredDirectory | Self::DirectoryOrGguf => "directory",
        }
    }

    /// What a missing artifact of this name would be, for the preflight's diagnostic.
    pub(crate) fn kind_for(self, path: &std::path::Path) -> &'static str {
        if self == Self::DirectoryOrGguf && path.extension().is_some_and(|ext| ext == "gguf") {
            "file"
        } else {
            self.as_str()
        }
    }

    fn requires_local_artifact(self, model_ref: Option<&str>) -> bool {
        !matches!(self, Self::RemoteOrFile) || model_ref.is_none_or(artifacts::is_local_reference)
    }

    pub fn artifact_available(self, model_ref: Option<&str>, path: &std::path::Path) -> bool {
        match self {
            Self::RequiredFile => path.is_file(),
            Self::RequiredDirectory => path.is_dir(),
            Self::DirectoryOrGguf => {
                path.is_dir()
                    || (path.extension().is_some_and(|ext| ext == "gguf") && path.is_file())
            }
            Self::RemoteOrFile => match model_ref {
                Some(reference) if !artifacts::is_local_reference(reference) => true,
                Some(reference) => {
                    std::path::Path::new(reference).is_file()
                        || std::path::Path::new(reference).is_dir()
                }
                None => path.is_file() || path.is_dir(),
            },
        }
    }
}

/// The launch options that set how many requests a backend serves at once.
///
/// One declaration serves everything that needs the slot count: the conversation cache (it saves
/// one slot, so it needs the single-slot value) and the published `parallel_slots` of a worker
/// pool (`model_slots`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParallelSlotsCapability {
    /// Flags that set the concurrent request count; the last one wins.
    pub flags: &'static [&'static str],
    /// The flag value that means a single slot (Strata spells that `0`).
    pub single_slot_value: u64,
    /// The most slots the backend accepts, when it has a hard limit.
    pub max_slots: Option<u32>,
    /// What the backend runs when the launch states no slot count; `None` when it does not say
    /// (or Inference Brain does not know it).
    pub default_when_absent: Option<DefaultSlots>,
    /// Whether a request can be sent to one chosen slot (llama.cpp's `id_slot`); the other engines
    /// place a request themselves.
    pub pin: bool,
    /// What the server does with requests that arrive while every slot is busy.
    pub overload: Overload,
    /// What turns off while the launch runs more than one slot (`DISABLES_*`): the schema greys
    /// these out for a launch with several slots, and the prompt cache skips its save for one.
    pub disables: &'static [&'static str],
}

/// The slot-save prompt cache (R-11): the engine saves and restores one slot, so a launch with
/// several slots has none.
pub(crate) const DISABLES_PROMPT_CACHE: &str = "slot-save-prompt-cache";
/// MTP drafting in batch slots (R-12): the engine drafts only for a single request unless it is
/// started with `--batch-mtp`, an option the supervised adapter does not take, so for a launch
/// Inference Brain builds it is always off in batch slots.
pub(crate) const DISABLES_MTP_DRAFTING: &str = "mtp-drafting";

impl ParallelSlotsCapability {
    /// Whether a launch with several slots has no slot-save prompt cache on this engine.
    pub fn disables_prompt_cache(&self) -> bool {
        self.disables.contains(&DISABLES_PROMPT_CACHE)
    }
}

/// What a server does with a request that arrives while every slot is busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overload {
    /// It waits, without a bound the server states (llama.cpp; vLLM does too, but declares no
    /// slot option, so its admission facts name no overload at all).
    Queue,
    /// The server answers 429 or 503 once its capacity is full (NInfer).
    Reject429,
    /// The queue has a bound the launch can set (Strata's `--max-queue`).
    Bounded,
}

/// What an engine does when a launch states no slot count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultSlots {
    /// How many requests it runs at once.
    pub count: u32,
    /// Whether the engine then sets a unified KV cache whatever the unified-KV switches of the
    /// launch say (llama.cpp: an absent or non-positive `-np` is auto, which is four slots and
    /// `kv_unified = true`, set after the arguments are read). Only a backend that splits its
    /// context evenly otherwise reads it; the switches decide once a count is stated.
    pub forces_unified_kv: bool,
}

/// How a backend's context budget (`-c`) relates to its parallel slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotContext {
    /// The context is not divided by slot count, so a per-slot window cannot be derived.
    Undivided,
    /// Every slot gets the whole context: no division and no pool, so the memory grows with the
    /// slot count (Strata's and PolyStrata's `--batch`).
    Replicated,
    /// `-c` is a total divided evenly across the slots (llama.cpp's `n_ctx / n_parallel`),
    /// unless a unified-KV flag pools it so any slot may use more than its share.
    SplitEvenly {
        /// Flags that pool the KV buffer across slots.
        unified_kv: &'static [&'static str],
        /// Flags that turn pooling back off; the last of either list wins.
        separate_kv: &'static [&'static str],
        /// The server pads the context of one slot to a whole number of these tokens, so an even
        /// share that is not one is not a figure a row can state per slot.
        block_tokens: u32,
    },
    /// Basalt divides the context among requests, or assigns an independent full window to each.
    SplitOrReplicated {
        count_flags: &'static [&'static str],
        full_context_flag: &'static str,
        min_per_slot: u32,
    },
    /// One KV pool, sized in tokens, serves every slot and is not split in advance (NInfer's
    /// `--kv-capacity`). A request may use the whole pool while the others are idle; if
    /// concurrent growth exhausts it the scheduler pauses a request and restores it later, so
    /// the pool divided by the slot count is the planning share, not a hard limit. It is further
    /// capped at the per-request limit.
    SharedPool {
        /// Flags that size the pool in tokens; the value is a number, or a word such as `auto`
        /// that leaves the pool unknown to Inference Brain. A launch without them gets a pool
        /// the size of the per-request limit.
        pool_flags: &'static [&'static str],
        /// Flags that cap one request's context; without them the entry's `context` applies.
        request_limit_flags: &'static [&'static str],
    },
}

/// The words of the catalog's `slot_policy`, which `/models` publishes as well.
const POLICY_SPLIT_EVENLY: &str = "split_evenly";
const POLICY_SHARED_POOL: &str = "shared_pool";
const POLICY_REPLICATED: &str = "replicated";

impl SlotContext {
    /// The newer Basalt server names its cache mode explicitly. A missing switch identifies
    /// the older divided-context command.
    pub(crate) fn per_request_pool(self, args: &[String]) -> Option<bool> {
        if !matches!(self, Self::SplitOrReplicated { .. }) {
            return None;
        }
        args.iter().enumerate().rev().find_map(|(index, arg)| {
            if arg == super::basalt::KV_POOL {
                let full = args.get(index + 1).map(String::as_str)
                    == Some(super::basalt::KV_POOL_VALUE_FULL);
                return Some(!full);
            }
            if let Some(value) = arg
                .strip_prefix(super::basalt::KV_POOL)
                .and_then(|rest| rest.strip_prefix('='))
            {
                return Some(value != super::basalt::KV_POOL_VALUE_FULL);
            }
            (arg == super::basalt::NO_KV_POOL).then_some(false)
        })
    }

    /// Split budget in a typed catalog row. Where the engine also takes a full-context switch,
    /// its raw row arguments follow the typed slot count on the command line.
    pub(crate) fn split_factor(self, typed: u32, args: &[String]) -> u32 {
        let Self::SplitOrReplicated {
            count_flags,
            full_context_flag,
            ..
        } = self
        else {
            return typed;
        };
        if args.iter().any(|arg| arg == full_context_flag) {
            return 1;
        }
        crate::args::last_stated_value_of(args, count_flags)
            .and_then(|count| count.parse::<u32>().ok())
            .filter(|count| *count > 0)
            .unwrap_or(typed)
    }

    /// Whether an engine that shares its context this way can run `policy` (a `slot_policy` word).
    /// llama.cpp divides it, or pools it when it has a unified-KV flag; a pooled engine only
    /// pools; a replicating one only replicates; an engine that does not divide it never splits,
    /// and whether it pools or replicates is not something that declaration says. A word that is
    /// no policy is offered by none.
    pub fn offers(self, policy: &str) -> bool {
        match self {
            Self::SplitEvenly { unified_kv, .. } => {
                policy == POLICY_SPLIT_EVENLY
                    || (policy == POLICY_SHARED_POOL && !unified_kv.is_empty())
            }
            Self::SplitOrReplicated { .. } => matches!(
                policy,
                POLICY_SPLIT_EVENLY | POLICY_REPLICATED | POLICY_SHARED_POOL
            ),
            Self::SharedPool { .. } => policy == POLICY_SHARED_POOL,
            Self::Replicated => policy == POLICY_REPLICATED,
            Self::Undivided => matches!(policy, POLICY_SHARED_POOL | POLICY_REPLICATED),
        }
    }

    /// The policy of an engine whose row names none, from how it shares its context; `None` for
    /// one that does not divide it, whose per-slot figure is the same under either policy it could
    /// have.
    pub fn default_policy(self) -> Option<&'static str> {
        match self {
            Self::SplitEvenly { .. } | Self::SplitOrReplicated { .. } => Some(POLICY_SPLIT_EVENLY),
            Self::SharedPool { .. } => Some(POLICY_SHARED_POOL),
            Self::Replicated => Some(POLICY_REPLICATED),
            Self::Undivided => None,
        }
    }
}

/// A field the engine reads on the **request** (R-13): one key of the request's JSON body, and the
/// start arguments that would fix it for every request that follows.
///
/// The word is the client's to send and the engine's to apply per request, never the launch's to
/// decide for all of them, so `options` is the list an adapter refuses in the row, a preset and a
/// request, in every spelling that engine's parser reads. The public inference port injects no
/// such field and strips none: a client's own member travels to the engine untouched, and the
/// budget of a runtime mode reaches a request through that mode's launch (R-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestField {
    /// The key in the request's JSON body, as the engine spells it.
    pub word: &'static str,
    /// The start arguments that would set it, each in a spelling this engine's parser reads.
    pub options: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendCapabilities {
    /// Request-only thinking control for the short visible-answer diagnostic.
    pub sample_thinking: super::SampleThinking,
    pub http_shutdown: Option<HttpShutdown>,
    pub slots_path: Option<&'static str>,
    pub prompt_cache: bool,
    /// Can snapshot and restore one slot's conversation. Only a launch whose effective
    /// parallelism equals `parallel_slots.single_slot_value` qualifies (see `prompt_cache`).
    pub conversation_cache: bool,
    /// The flags that set the concurrent request count (see `model_slots`).
    pub parallel_slots: Option<ParallelSlotsCapability>,
    /// How the context budget maps onto parallel slots.
    pub slot_context: SlotContext,
    /// Launch options that only work, or only make sense, with a single slot: a worker-pool
    /// launch (several slots) must not carry them.
    pub single_slot_flags: &'static [&'static str],
    /// Launch options whose file the backend rewrites while it runs (a learned profile it
    /// flushes on stop). Their size and mtime are the engine's own state, not weights, so they
    /// stay out of the weight identity of a model profile and a prompt cache; counting them
    /// would turn every restart into a new profile.
    pub runtime_written_options: &'static [&'static str],
    pub prompt_cache_writeback: bool,
    pub artifact_policy: ArtifactPolicy,
    pub artifact_arguments: artifacts::ArtifactArguments,
    pub context_probe: bool,
    pub restart_modes: bool,
    pub process_group: bool,
    pub telemetry: TelemetryStrategy,
    /// The whole weight file stands on the card, so its size on disk is a fair start for the
    /// estimate: the memory figure (`launch::estimate`) counts the file for an engine that
    /// qualifies and nothing for one that does not. A backend that streams its weights from RAM,
    /// keeps them in a directory of shards, or takes a share of the card does not qualify. This
    /// is the **estimate's** gate, not the size's: the row's `artifact_bytes` is published for
    /// every engine whose artifact is local, and one launch's answer to "are the weights
    /// on the card" is its rule's (`fit`), which for a FreeToken row the adapter decides.
    pub weights_in_vram: bool,
    /// How a launch of this engine is placed on the machine, and what the fit reads of the plan
    /// to say so (`backend_kind::fit_rules`). `launcher::fit` dispatches on this data; no call
    /// site branches on the kind.
    pub(crate) fit: FitRule,
    /// Takes `-ngl` / `--fit`: weights that do not fit are partly offloaded to system RAM, so
    /// an argument list that sets neither can still leave the card short of the file's size.
    pub gpu_layer_offload: bool,
    /// The fields of the request this engine reads (R-13), and the arguments that would fix them.
    /// Empty for an engine that reads none — every engine reads the fields of the API it serves,
    /// and this names the ones whose value a launch must not decide for every request.
    pub request_fields: &'static [RequestField],
    /// What the kind declares for the choice of an engine on a machine (R2-1): the cards it can
    /// use, what it is built to be fast at, which models it reads.
    pub profile: EngineProfile,
    /// The tools the engine needs to build a kernel its prebuilt cache lacks, for a start
    /// precondition (`launcher::kernel_jit`). `None` for an engine with no such fallback.
    pub kernel_jit: Option<&'static KernelJit>,
    /// The engine's own completeness check of the model before a start, run by
    /// `launcher::validate_launch` before the running model is stopped
    /// (`launcher::inspect`). `None` for an engine that offers none.
    pub(crate) inspect: Option<&'static super::edge0::InspectCheck>,
    /// How the engine turns images on: the projector file of the row, a flag of its arguments,
    /// nothing the launch can say, or no images at all (`backend_kind::vision`).
    pub(crate) vision: VisionSwitch,
    /// The context a `yarn` rope scaling starts from when neither the launch (`--yarn-orig-ctx`)
    /// nor the file's header (`<arch>.rope.scaling.original_context_length`) says: `Some` for an
    /// engine that compiles one in (Strata, [`STRATA_YARN_ORIGINAL`]), `None` for one that falls
    /// back to the context length the file states (llama.cpp: `--yarn-orig-ctx 0` is the model's
    /// training context) and for one that has no such option.
    pub(crate) rope_original_fixed: Option<u64>,
}

impl BackendCapabilities {
    pub fn requires_local_artifact(self, model_ref: Option<&str>) -> bool {
        self.artifact_policy.requires_local_artifact(model_ref)
    }

    pub fn artifact_available(self, model_ref: Option<&str>, path: &std::path::Path) -> bool {
        self.artifact_policy.artifact_available(model_ref, path)
    }
}

impl BackendKind {
    pub fn artifact_available(self, model_ref: Option<&str>, path: &std::path::Path) -> bool {
        self.capabilities().artifact_available(model_ref, path)
    }

    pub fn capabilities(self) -> BackendCapabilities {
        self.spec().caps
    }

    pub fn from_legacy_label(label: &str) -> Self {
        if label.to_ascii_lowercase().contains("vllm") {
            Self::Vllm
        } else {
            Self::LlamaCpp
        }
    }
}

/// The launch adds no flag of its own.
pub(super) const NO_LAUNCH_HOOKS: LaunchHooks = LaunchHooks {
    slot_cache: None,
    metrics_flag: None,
    request_log: None,
};

/// `--host` and `--port`, and the launch (the catalog row, or the engine's default) picks the host.
const LISTEN_HOST_FROM_LAUNCH: ListenSpec = ListenSpec {
    host_flag: "--host",
    port_flag: "--port",
    host: HostPolicy::FromLaunch,
};

/// `--host` and `--port`, and Inference Brain always passes the loopback host.
pub(super) const LISTEN_ON_LOOPBACK: ListenSpec = ListenSpec {
    host_flag: "--host",
    port_flag: "--port",
    host: HostPolicy::Fixed("127.0.0.1"),
};

const LLAMA_CPP_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    sample_thinking: super::SampleThinking::Template,
    http_shutdown: None,
    slots_path: Some("/slots"),
    prompt_cache: true,
    conversation_cache: true,
    parallel_slots: Some(ParallelSlotsCapability {
        flags: &["--parallel", "-np"],
        single_slot_value: 1,
        max_slots: None,
        // `-np` absent (or `-1`) is auto: four slots, and a unified KV cache that no
        // `--no-kv-unified` undoes.
        default_when_absent: Some(DefaultSlots {
            count: 4,
            forces_unified_kv: true,
        }),
        // `id_slot` sends a request to one slot. A launch with several slots has no slot-save
        // prompt cache (R-11).
        pin: true,
        overload: Overload::Queue,
        disables: &[DISABLES_PROMPT_CACHE],
    }),
    slot_context: SlotContext::SplitEvenly {
        unified_kv: &["--kv-unified", "-kvu"],
        separate_kv: &["--no-kv-unified", "-no-kvu"],
        block_tokens: 256,
    },
    // `--kv-stream-arena-mib` requires `-np 1`; a slot save path restores one slot.
    single_slot_flags: &[
        "--kv-stream-arena-mib",
        "--kv-stream-stage-mib",
        "--slot-save-path",
    ],
    runtime_written_options: &[],
    prompt_cache_writeback: false,
    artifact_policy: ArtifactPolicy::RequiredFile,
    artifact_arguments: artifacts::LLAMA_CPP,
    context_probe: true,
    restart_modes: true,
    process_group: true,
    weights_in_vram: true,
    gpu_layer_offload: true,
    fit: FIT_LLAMA_CPP,
    telemetry: TelemetryStrategy::LlamaCppMetrics,
    request_fields: &[],
    profile: LLAMA_CPP_PROFILE,
    kernel_jit: None,
    inspect: None,
    vision: VisionSwitch::ProjectorKey {
        prefer: &["F16", "BF16"],
    },
    rope_original_fixed: None,
};

/// The lines `llama-server` writes when it is up, and the longest a start may take: a large model
/// from a cold disk loads for many minutes.
const LLAMA_CPP_LOG_MARKERS: LogMarkers = LogMarkers {
    main_loop: "main: starting the main loop...",
    slots_idle: "srv  update_slots: all slots are idle",
    listening: &[
        "srv  llama_server: listening on",
        "srv  server_on_li: listening on",
    ],
    timeout: std::time::Duration::from_secs(1_800),
};

pub(super) static LLAMA_CPP_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::LlamaCpp,
    family: EngineFamily::LlamaCpp,
    variant: None,
    label: "llama.cpp",
    project_url: Some("https://github.com/ggml-org/llama.cpp"),
    caps: LLAMA_CPP_CAPABILITIES,
    readiness: ReadinessSpec::Log(LLAMA_CPP_LOG_MARKERS),
    artifacts: artifacts::LLAMA_CPP,
    listen: LISTEN_HOST_FROM_LAUNCH,
    launch: LaunchHooks {
        slot_cache: Some(SlotCacheFlags {
            save_path: "--slot-save-path",
            stage_path: None,
            // The same list for every backend that injects a slot path: the supervisor strips
            // both when the cache directory turns out to be unusable.
            strip_on_failure: &["--slot-save-path", "--expert-profile-save"],
        }),
        // llama.cpp serves `/metrics` only when asked to.
        metrics_flag: Some("--metrics"),
        request_log: None,
    },
    features: LLAMA_CPP_FEATURES,
    knobs: LLAMA_CPP_KNOBS,
    reserved: &[],
    rules: LLAMA_CPP_RULES,
    file_rules: LLAMA_CPP_FILE_RULES,
    kv_types: LLAMA_CPP_KV_TYPES,
    kv_rules: LLAMA_CPP_KV_RULES,
    long_option_underscores: true,
    long_option_prefixes: false,
    variant_rule: None,
    telemetry_schemas: &[],
    qualified_versions: &[],
};

/// What vLLM reads on the request, and the arguments that would fix it for every request (R-13).
///
/// The thinking budget is a field of the request: the client sends `thinking_token_budget`, and a
/// server that decided it at the start would answer every request with one client's number. The
/// two spellings are the ones this engine's parser reads (`_` for `-` in a long option); an
/// unambiguous abbreviation of either counts too, because `long_option_prefixes` says the parser
/// takes one, and the adapter refuses the field the way the engine reads its arguments.
const VLLM_REQUEST_FIELDS: &[RequestField] = &[RequestField {
    word: "thinking_token_budget",
    options: &["--thinking-token-budget", "--thinking_token_budget"],
}];

const VLLM_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    sample_thinking: super::SampleThinking::Template,
    http_shutdown: None,
    slots_path: None,
    prompt_cache: false,
    conversation_cache: false,
    parallel_slots: None,
    slot_context: SlotContext::Undivided,
    single_slot_flags: &[],
    runtime_written_options: &[],
    prompt_cache_writeback: false,
    artifact_policy: ArtifactPolicy::RemoteOrFile,
    artifact_arguments: artifacts::VLLM,
    context_probe: false,
    restart_modes: false,
    process_group: true,
    weights_in_vram: false,
    gpu_layer_offload: false,
    fit: FIT_VLLM,
    telemetry: TelemetryStrategy::Unavailable(TelemetryGap::NotRead),
    request_fields: VLLM_REQUEST_FIELDS,
    profile: VLLM_PROFILE,
    kernel_jit: None,
    inspect: None,
    vision: VisionSwitch::Own,
    rope_original_fixed: None,
};

/// The vLLM options that are knobs. vLLM's argument parser reads `_` for `-` in a long option, so
/// each flag has both spellings. The domain of `--kv-cache-dtype` depends on the attention backend
/// and the GPU, and `--max-model-len` also takes `auto`, `-1` and a `k` or `m` suffix, so none of
/// the three is closed to a list.
const VLLM_KNOBS: &[KnobDecl] = &[
    // The row's `context` is the default of `--max-model-len` (the preset's context option, which
    // the adapter passes on as `--max-model-len`, stands in front of it).
    KnobDecl {
        row_key: Some(RowKey::Context),
        outranks_preset: true,
        ..KnobDecl::new(
            Knob::Slots,
            "ceiling",
            &["--max-model-len", "--max_model_len"],
            ValueRule::NonEmpty,
        )
    },
    KnobDecl::new(
        Knob::Slots,
        "count",
        &["--max-num-seqs", "--max_num_seqs"],
        ValueRule::UInt { min: 1, max: None },
    ),
    KnobDecl::new(
        Knob::Kv,
        "dtype",
        &["--kv-cache-dtype", "--kv_cache_dtype"],
        ValueRule::NonEmpty,
    ),
    KnobDecl::new(
        Knob::PrefillChunk,
        "tokens",
        &["--max-num-batched-tokens", "--max_num_batched_tokens"],
        ValueRule::UInt { min: 1, max: None },
    ),
    // A JSON object in one argument.
    KnobDecl::new(
        Knob::Speculative,
        "config",
        &["--speculative-config", "--speculative_config"],
        ValueRule::Text,
    ),
    // `auto`, `vllm` or a path.
    KnobDecl::new(
        Knob::Sampling,
        "defaults",
        &["--generation-config", "--generation_config"],
        ValueRule::NonEmpty,
    ),
    KnobDecl::new(
        Knob::Reasoning,
        "parser",
        &["--reasoning-parser", "--reasoning_parser"],
        ValueRule::NonEmpty,
    ),
    // Whether a thinking model thinks for the requests that name nothing: the default keyword
    // arguments of the chat template (`--default-chat-template-kwargs`, vLLM's own option), which
    // a request's `chat_template_kwargs` beat key by key. The key is `enable_thinking`, which the
    // Qwen3 family's templates read; a template that reads another key (`thinking`) is left
    // unmoved by it, which is why only `on` and `off` are typed and any other text stays a raw
    // argument. `auto` is the option left out.
    KnobDecl {
        words: &[
            ("on", VLLM_THINKING_ON),
            ("off", VLLM_THINKING_OFF),
            ("auto", ""),
        ],
        ..KnobDecl::new(
            Knob::Reasoning,
            "mode",
            &[
                "--default-chat-template-kwargs",
                "--default_chat_template_kwargs",
            ],
            ValueRule::OneOf(&[VLLM_THINKING_ON, VLLM_THINKING_OFF]),
        )
    },
];

/// The default chat template keyword arguments that turn a Qwen3-style template's thinking on and
/// off: the text vLLM's option takes, written as the vLLM documentation writes it.
const VLLM_THINKING_ON: &str = r#"{"enable_thinking": true}"#;
const VLLM_THINKING_OFF: &str = r#"{"enable_thinking": false}"#;

pub(super) static VLLM_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::Vllm,
    family: EngineFamily::Vllm,
    variant: None,
    label: "vLLM",
    project_url: Some("https://github.com/vllm-project/vllm"),
    caps: VLLM_CAPABILITIES,
    readiness: ReadinessSpec::Http(HttpReadiness {
        path: "/health",
        ready_marker: "vllm /health ready",
        required_json_fields: &[],
        required_json_bool_fields: &[],
        monitor_after_ready: false,
        restore_idle: None,
        // vLLM compiles its graphs (torch.compile, CUDA graphs) before `/health` answers: a 0.6B
        // model took 224 s on its first start on Windows and 28 to 39 s after, so a start is given
        // the half hour llama.cpp, Strata and FreeToken get.
        timeout: std::time::Duration::from_secs(1_800),
    }),
    artifacts: artifacts::VLLM,
    listen: LISTEN_HOST_FROM_LAUNCH,
    launch: NO_LAUNCH_HOOKS,
    features: &[],
    knobs: VLLM_KNOBS,
    reserved: &[],
    rules: &[],
    file_rules: &[],
    kv_types: &[],
    kv_rules: KvEngineRules::NONE,
    long_option_underscores: false,
    long_option_prefixes: true,
    variant_rule: None,
    telemetry_schemas: &[],
    qualified_versions: &[],
};

const NINFER_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    sample_thinking: super::SampleThinking::Flag,
    http_shutdown: None,
    slots_path: None,
    prompt_cache: false,
    conversation_cache: false,
    // `--max-concurrency` sets the resident execution lanes, valid range 1..8
    // (docs/serving.md in the NInfer checkout). The KV pool is one shared
    // `--kv-capacity`, and omitting it makes the pool as large as `--max-context`.
    parallel_slots: Some(ParallelSlotsCapability {
        flags: &["--max-concurrency"],
        single_slot_value: 1,
        max_slots: Some(8),
        // One lane. Its KV is a shared pool by design (`SlotContext::SharedPool`), not by a switch.
        default_when_absent: Some(DefaultSlots {
            count: 1,
            forces_unified_kv: false,
        }),
        pin: false,
        // Once its lanes and pending requests are full it answers 429 or 503.
        overload: Overload::Reject429,
        disables: &[],
    }),
    slot_context: SlotContext::SharedPool {
        pool_flags: &["--kv-capacity"],
        request_limit_flags: &["--max-context"],
    },
    single_slot_flags: &[],
    runtime_written_options: &[],
    prompt_cache_writeback: false,
    artifact_policy: ArtifactPolicy::RequiredFile,
    artifact_arguments: artifacts::NINFER,
    context_probe: false,
    restart_modes: false,
    process_group: true,
    weights_in_vram: true,
    gpu_layer_offload: false,
    fit: FIT_NINFER,
    telemetry: TelemetryStrategy::NinferRequestLog,
    request_fields: &[],
    profile: NINFER_PROFILE,
    kernel_jit: None,
    inspect: None,
    vision: VisionSwitch::Flag { flag: "--vision" },
    rope_original_fixed: None,
};

/// The request-log schemas NInfer's performance session reads, a union of the numbers the engine
/// lines wrote. Upstream skipped 22. 23 to 25 add cache, scheduling and admission diagnostics
/// without changing the counters and timings the session reads. 27 is the GSQ-RCO fork's log (no
/// `request_scheduling` events), checked against a real serving log
/// (`tests/fixtures/telemetry/ninfer-gsq-v27.jsonl`). 29 is what the upstream line and the
/// ninfer-all line write at their current releases, with the same fields read here; its fixture
/// (`tests/fixtures/telemetry/ninfer-v29.jsonl`) is synthetic until a real capture exists. Below
/// 28 the same number can mean different fields on the two lines, and there is no fixture of 22,
/// 26 or 28 (both lines wrote 28), so they stay refused: a changed wire contract must not silently
/// corrupt prices. The current upstream schema (33) retains the consumed fields of 29.
const NINFER_LOG_SCHEMAS: &[u64] = &[20, 21, 23, 24, 25, 27, 29, 33];

pub(super) static NINFER_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::NInfer,
    family: EngineFamily::NInfer,
    variant: None,
    label: "NInfer",
    project_url: Some("https://github.com/Neroued/ninfer"),
    caps: NINFER_CAPABILITIES,
    readiness: ReadinessSpec::Http(HttpReadiness {
        path: "/health",
        ready_marker: "ninfer /health ready",
        required_json_fields: &[],
        required_json_bool_fields: &[],
        monitor_after_ready: false,
        restore_idle: None,
        timeout: std::time::Duration::from_secs(30),
    }),
    artifacts: artifacts::NINFER,
    listen: LISTEN_ON_LOOPBACK,
    launch: LaunchHooks {
        request_log: Some(RequestLogFlags {
            path_flag: "--request-log-jsonl",
            stats_interval_flag: "--log-stats-interval-ms",
        }),
        ..NO_LAUNCH_HOOKS
    },
    features: &[],
    knobs: NINFER_KNOBS,
    reserved: &[],
    rules: NINFER_RULES,
    file_rules: &[],
    kv_types: NINFER_KV_TYPES,
    kv_rules: KvEngineRules::NONE,
    long_option_underscores: false,
    long_option_prefixes: false,
    variant_rule: None,
    telemetry_schemas: NINFER_LOG_SCHEMAS,
    qualified_versions: &[],
};

const FREETOKEN_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    sample_thinking: super::SampleThinking::Template,
    http_shutdown: None,
    slots_path: None,
    prompt_cache: false,
    conversation_cache: false,
    parallel_slots: None,
    slot_context: SlotContext::Undivided,
    single_slot_flags: &[],
    runtime_written_options: &[],
    prompt_cache_writeback: false,
    artifact_policy: ArtifactPolicy::DirectoryOrGguf,
    artifact_arguments: artifacts::FREETOKEN,
    context_probe: false,
    restart_modes: false,
    process_group: true,
    weights_in_vram: false,
    gpu_layer_offload: false,
    fit: FIT_FREETOKEN,
    telemetry: TelemetryStrategy::FreeTokenStats,
    request_fields: &[],
    profile: FREETOKEN_PROFILE,
    kernel_jit: Some(&FREETOKEN_JIT),
    inspect: None,
    vision: VisionSwitch::Own,
    rope_original_fixed: None,
};

/// The FreeToken options that are knobs, as its `argparse` CLI reads them (0.2.3): `--flag value`
/// or `--flag=value`, the last occurrence counting. A deprecated alias that maps to the same
/// option is a spelling of its field. `--gpu` is not a row: it is a host setting
/// (`HostSettings::gpu`) that the adapter fills in when the launch carries none.
const FREETOKEN_KNOBS: &[KnobDecl] = &[
    // The context. The adapter writes the row's `context` as both options, which the server names
    // as the longest sequence (`--max-seq-len-override`, "from checkpoint" without it) and the
    // tokens it sizes its pool for (`--num-tokens`), and refuses them in every source: the flags
    // are here so that the command the adapter built reads back, and the row's key (or
    // `profile.context_per_slot`) is where the figure is read and edited. The model's own length
    // is its `config.json`'s.
    KnobDecl {
        row_key: Some(RowKey::Context),
        ..KnobDecl::new(
            Knob::Slots,
            "ceiling",
            &["--max-seq-len-override", "--num-tokens"],
            ValueRule::UInt {
                min: 1,
                max: Some(u32::MAX as u64),
            },
        )
    },
    // Requests the engine runs at once; it runs four when nothing says. This is no
    // `parallel_slots` option: Inference Brain publishes no slot count for FreeToken. Only the
    // exact spellings are read, so an `argparse` abbreviation (`--max-running 8`) leaves the
    // reading at the default four.
    KnobDecl {
        default: Some("4"),
        ..KnobDecl::new(
            Knob::Slots,
            "count",
            &["--max-running-requests"],
            ValueRule::UInt { min: 1, max: None },
        )
    },
    // `--moe-backend` is the deprecated spelling of the same option. The choices are those of the
    // pinned package (0.2.3); a newer strategy is for the engine to accept.
    KnobDecl::new(
        Knob::Placement,
        "moe_strategy",
        &["--moe-strategy", "--moe-backend"],
        ValueRule::OneOf(&["auto", "fused", "offload", "cpu", "hybrid"]),
    ),
    // The number of expert slots in GPU memory; excludes `--moe-cache-rate` and `--moe-cache-auto`,
    // which no row lists.
    KnobDecl::new(
        Knob::Placement,
        "moe_cache_size",
        &["--moe-cache-size"],
        ValueRule::UInt { min: 0, max: None },
    ),
    KnobDecl::new(
        Knob::Placement,
        "memory_ratio",
        &["--memory-ratio"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    KnobDecl::new(
        Knob::Placement,
        "ple_backend",
        &["--ple-backend"],
        ValueRule::OneOf(&["pinned", "disk"]),
    ),
    // `--max-extend-length` is the other name `argparse` gives this option.
    KnobDecl::new(
        Knob::PrefillChunk,
        "tokens",
        &["--max-prefill-length", "--max-extend-length"],
        ValueRule::UInt { min: 1, max: None },
    ),
    KnobDecl {
        unspellable: &["unlimited"],
        ..KnobDecl::new(
            Knob::MaxOutputTokens,
            "tokens",
            &["--max-output-tokens"],
            ValueRule::UInt { min: 1, max: None },
        )
    },
    // The parsers the package knows grow with the model families it supports (`auto`, `off`,
    // `qwen3`, `glm`, ...), so the choices are the engine's to refuse.
    KnobDecl::new(
        Knob::Reasoning,
        "parser",
        &["--reasoning-parser"],
        ValueRule::NonEmpty,
    ),
];

pub(super) static FREETOKEN_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::FreeToken,
    family: EngineFamily::FreeToken,
    variant: None,
    label: "FreeToken",
    project_url: Some("https://github.com/FlashML-org/FreeToken"),
    caps: FREETOKEN_CAPABILITIES,
    readiness: ReadinessSpec::Http(HttpReadiness {
        path: "/health",
        ready_marker: "freetoken /health serving",
        required_json_fields: &[("status", "ok"), ("maintenance", "serving")],
        required_json_bool_fields: &[],
        monitor_after_ready: false,
        restore_idle: None,
        timeout: std::time::Duration::from_secs(1_800),
    }),
    artifacts: artifacts::FREETOKEN,
    listen: LISTEN_ON_LOOPBACK,
    launch: NO_LAUNCH_HOOKS,
    features: &[],
    knobs: FREETOKEN_KNOBS,
    reserved: &[],
    rules: &[],
    file_rules: &[],
    kv_types: &[],
    kv_rules: KvEngineRules::NONE,
    long_option_underscores: false,
    long_option_prefixes: true,
    variant_rule: None,
    telemetry_schemas: &[],
    qualified_versions: &[],
};

/// The original context Strata starts a `yarn` scaling from when the row states no
/// `--yarn-orig-ctx` and the file's header has no `<arch>.rope.scaling.original_context_length`:
/// the figure the engine compiles in (`include/strata/kernels/rope_scaling.hpp`, `orig_ctx`;
/// `src/program/generate.cpp` takes the flag, else the header key, else this, never the file's
/// `context_length`; read at the engine release 0.1.59, `v0.2.13`).
const STRATA_YARN_ORIGINAL: u64 = 262_144;

const STRATA_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    sample_thinking: super::SampleThinking::Effort,
    http_shutdown: Some(HttpShutdown {
        path: "/unload",
        timeout: std::time::Duration::from_secs(25),
        enabling_option: "--expert-profile-save",
        success_field: "status",
        success_values: &["unloaded", "not loaded"],
    }),
    slots_path: None,
    prompt_cache: true,
    conversation_cache: true,
    // The engine's `--batch N` (`--slots N` is the same option): N requests decode together, each
    // with the whole context. Its window holds eight; zero, and one, are a single request. The
    // engine's default is not declared.
    parallel_slots: Some(ParallelSlotsCapability {
        flags: &["--batch", "--slots"],
        single_slot_value: 0,
        max_slots: Some(8),
        default_when_absent: None,
        pin: false,
        // The server queues up to its `--max-queue`, which Inference Brain does not set.
        overload: Overload::Bounded,
        // The server answers 501 to a slot save while batch slots run (R-11), and the engine
        // drafts with MTP for a single request only (R-12).
        disables: &[DISABLES_PROMPT_CACHE, DISABLES_MTP_DRAFTING],
    }),
    slot_context: SlotContext::Replicated,
    single_slot_flags: &[],
    runtime_written_options: &[],
    prompt_cache_writeback: true,
    artifact_policy: ArtifactPolicy::RequiredFile,
    artifact_arguments: artifacts::STRATA,
    context_probe: false,
    restart_modes: false,
    process_group: true,
    weights_in_vram: false,
    gpu_layer_offload: false,
    fit: FIT_STRATA,
    telemetry: TelemetryStrategy::StrataMetrics,
    request_fields: &[],
    profile: STRATA_PROFILE,
    kernel_jit: None,
    inspect: None,
    vision: VisionSwitch::ProjectorAndFlag {
        flag: "--vision",
        prefer: &["BF16", "F16"],
    },
    rope_original_fixed: Some(STRATA_YARN_ORIGINAL),
};

pub(super) static STRATA_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::Strata,
    family: EngineFamily::Strata,
    variant: None,
    label: "Strata",
    project_url: Some("https://github.com/Niko1221/Strata"),
    caps: STRATA_CAPABILITIES,
    readiness: ReadinessSpec::Http(HttpReadiness {
        path: "/health",
        ready_marker: "strata /health loaded",
        required_json_fields: &[("status", "ok")],
        required_json_bool_fields: &[("loaded", true)],
        monitor_after_ready: true,
        restore_idle: Some(HttpIdleProbe {
            path: "/status",
            required_json_bool_fields: &[("busy", false)],
        }),
        timeout: std::time::Duration::from_secs(1_800),
    }),
    artifacts: artifacts::STRATA,
    listen: LISTEN_ON_LOOPBACK,
    launch: LaunchHooks {
        slot_cache: Some(SlotCacheFlags {
            save_path: "--slot-save-path",
            stage_path: Some("--slot-save-stage-path"),
            // The learned expert profile lives under the slot-cache directory and goes with it.
            strip_on_failure: &["--slot-save-path", "--expert-profile-save"],
        }),
        ..NO_LAUNCH_HOOKS
    },
    features: STRATA_FEATURES,
    knobs: STRATA_KNOBS,
    reserved: STRATA_RESERVED,
    rules: STRATA_RULES,
    file_rules: &[],
    kv_types: STRATA_KV_TYPES,
    kv_rules: KvEngineRules::NONE,
    long_option_underscores: false,
    long_option_prefixes: false,
    variant_rule: Some(POLY_VARIANT),
    telemetry_schemas: &[],
    qualified_versions: STRATA_QUALIFIED_VERSIONS,
};

/// Strata's server, so readiness, shutdown and telemetry are Strata's. The engine
/// keeps no slot state Inference Brain has qualified, and the learned expert profile
/// (always passed as `--expert-profile`) is flushed by the same `/unload`.
const POLYSTRATA_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    sample_thinking: super::SampleThinking::Effort,
    http_shutdown: Some(HttpShutdown {
        path: "/unload",
        timeout: std::time::Duration::from_secs(25),
        enabling_option: "--expert-profile",
        success_field: "status",
        success_values: &["unloaded", "not loaded"],
    }),
    slots_path: None,
    prompt_cache: false,
    conversation_cache: false,
    // The same server and the same option: the engine's `--batch N` (0 to 8; `--slots N`). The
    // engine keeps no slot state Inference Brain has qualified, so there is nothing to disable.
    parallel_slots: Some(ParallelSlotsCapability {
        flags: &["--batch", "--slots"],
        single_slot_value: 0,
        max_slots: Some(8),
        default_when_absent: None,
        pin: false,
        overload: Overload::Bounded,
        disables: &[],
    }),
    slot_context: SlotContext::Replicated,
    single_slot_flags: &[],
    // The engine rewrites the learned profile when it stops.
    runtime_written_options: &["--expert-profile"],
    prompt_cache_writeback: false,
    artifact_policy: ArtifactPolicy::RequiredFile,
    artifact_arguments: artifacts::POLYSTRATA,
    context_probe: false,
    restart_modes: false,
    process_group: true,
    weights_in_vram: false,
    gpu_layer_offload: false,
    fit: FIT_POLYSTRATA,
    telemetry: TelemetryStrategy::StrataMetrics,
    request_fields: &[],
    profile: POLYSTRATA_PROFILE,
    kernel_jit: None,
    inspect: None,
    vision: VisionSwitch::None,
    rope_original_fixed: None,
};

/// PolyStrata keeps its own wire and catalog id and runs as the `poly` variant of the Strata family.
pub(super) static POLYSTRATA_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::PolyStrata,
    family: EngineFamily::Strata,
    variant: Some("poly"),
    label: "PolyStrata",
    project_url: Some("https://github.com/simplexai-labs/PolyStrata"),
    caps: POLYSTRATA_CAPABILITIES,
    readiness: ReadinessSpec::Http(HttpReadiness {
        path: "/health",
        ready_marker: "polystrata /health loaded",
        required_json_fields: &[("status", "ok")],
        required_json_bool_fields: &[("loaded", true)],
        monitor_after_ready: true,
        restore_idle: None,
        timeout: std::time::Duration::from_secs(1_800),
    }),
    artifacts: artifacts::POLYSTRATA,
    listen: LISTEN_ON_LOOPBACK,
    launch: NO_LAUNCH_HOOKS,
    features: POLYSTRATA_FEATURES,
    knobs: POLYSTRATA_KNOBS,
    reserved: POLYSTRATA_RESERVED,
    rules: POLYSTRATA_RULES,
    file_rules: &[],
    kv_types: &[],
    kv_rules: KvEngineRules::NONE,
    long_option_underscores: false,
    long_option_prefixes: false,
    variant_rule: Some(POLY_VARIANT),
    telemetry_schemas: &[],
    qualified_versions: &[],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llama_cpp_and_strata_declare_slot_prompt_cache_support() {
        assert!(BackendKind::LlamaCpp.capabilities().prompt_cache);
        assert!(BackendKind::Strata.capabilities().prompt_cache);
        assert!(BackendKind::Strata.capabilities().prompt_cache_writeback);
        assert!(!BackendKind::LlamaCpp.capabilities().prompt_cache_writeback);
        assert!(!BackendKind::NInfer.capabilities().prompt_cache_writeback);
        assert!(!BackendKind::NInfer.capabilities().prompt_cache);
        assert!(!BackendKind::Vllm.capabilities().prompt_cache);
    }

    #[test]
    fn only_strata_and_polystrata_declare_a_native_http_shutdown() {
        // The option each declares to opt in: one that is always on the command line makes
        // every stop flush the learned expert counts, the other opts in per launch.
        let enabling_option = |kind| match kind {
            BackendKind::Strata => Some("--expert-profile-save"),
            BackendKind::PolyStrata => Some("--expert-profile"),
            _ => None,
        };
        for kind in BackendKind::ALL {
            let name = kind.as_str();
            let shutdown = kind.capabilities().http_shutdown;
            let Some(option) = enabling_option(kind) else {
                assert!(shutdown.is_none(), "{name} declares a native shutdown");
                continue;
            };
            let shutdown = shutdown.unwrap_or_else(|| panic!("{name} declares no shutdown"));
            assert_eq!(shutdown.path, "/unload", "{name}");
            assert_eq!(shutdown.enabling_option, option, "{name}");
            assert_eq!(
                shutdown.timeout,
                std::time::Duration::from_secs(25),
                "{name}"
            );
            assert_eq!(shutdown.success_field, "status", "{name}");
            assert_eq!(
                shutdown.success_values,
                &["unloaded", "not loaded"],
                "{name}"
            );
        }
    }

    #[test]
    fn telemetry_strategy_is_declared_per_backend() {
        assert_eq!(
            BackendKind::LlamaCpp.capabilities().telemetry,
            TelemetryStrategy::LlamaCppMetrics
        );
        assert_eq!(
            BackendKind::NInfer.capabilities().telemetry,
            TelemetryStrategy::NinferRequestLog
        );
        assert_eq!(
            BackendKind::Vllm.capabilities().telemetry,
            TelemetryStrategy::Unavailable(TelemetryGap::NotRead)
        );
    }

    #[test]
    fn only_backends_that_time_their_requests_say_when_the_model_worked() {
        let times = |kind: BackendKind| kind.capabilities().telemetry.times_requests();
        assert!(times(BackendKind::Strata));
        assert!(times(BackendKind::NInfer));
        assert!(times(BackendKind::LlamaCpp));
        assert!(!times(BackendKind::FreeToken));
        assert!(!times(BackendKind::Vllm));
    }

    #[test]
    fn http_readiness_is_an_atomic_spec_value() {
        assert_eq!(
            BackendKind::Vllm.spec().readiness.http(),
            Some(HttpReadiness {
                path: "/health",
                ready_marker: "vllm /health ready",
                required_json_fields: &[],
                required_json_bool_fields: &[],
                monitor_after_ready: false,
                restore_idle: None,
                timeout: std::time::Duration::from_secs(1_800),
            })
        );
        assert_eq!(
            BackendKind::NInfer.spec().readiness.http(),
            Some(HttpReadiness {
                path: "/health",
                ready_marker: "ninfer /health ready",
                required_json_fields: &[],
                required_json_bool_fields: &[],
                monitor_after_ready: false,
                restore_idle: None,
                timeout: std::time::Duration::from_secs(30),
            })
        );
        assert_eq!(BackendKind::LlamaCpp.spec().readiness.http(), None);
    }

    #[test]
    fn local_artifact_requirement_combines_capability_and_model_reference() {
        assert!(
            BackendKind::LlamaCpp
                .capabilities()
                .requires_local_artifact(Some("ignored/remote-ref"))
        );
        assert!(
            BackendKind::NInfer
                .capabilities()
                .requires_local_artifact(Some("ignored/remote-ref"))
        );
        assert!(
            BackendKind::Vllm
                .capabilities()
                .requires_local_artifact(None)
        );
        assert!(
            !BackendKind::Vllm
                .capabilities()
                .requires_local_artifact(Some("org/model"))
        );
    }

    #[test]
    fn freetoken_declares_its_local_artifacts_and_http_contract() {
        let capabilities = BackendKind::FreeToken.capabilities();
        let readiness = BackendKind::FreeToken.spec().readiness.http().unwrap();

        assert_eq!(BackendKind::FreeToken.as_str(), "freetoken");
        assert_eq!(BackendKind::FreeToken.default_runtime_id(), "freetoken");
        assert_eq!(
            capabilities.artifact_policy,
            ArtifactPolicy::DirectoryOrGguf
        );
        assert_eq!(capabilities.artifact_policy.as_str(), "directory");
        assert_eq!(readiness.path, "/health");
        assert_eq!(
            readiness.required_json_fields,
            &[("status", "ok"), ("maintenance", "serving")]
        );
        assert_eq!(readiness.timeout, std::time::Duration::from_secs(1_800));
        assert!(readiness.timeout > std::time::Duration::from_secs(30));
        assert_eq!(capabilities.slots_path, None);
        assert!(!capabilities.prompt_cache);
        assert!(!capabilities.context_probe);
        assert!(!capabilities.restart_modes);
        assert!(capabilities.process_group);
        // FreeToken publishes live rates and cumulative token counts on /v1/stats, so it is
        // no longer telemetry-blind. Unlike llama.cpp it needs no launch flag to enable them.
        assert_eq!(capabilities.telemetry, TelemetryStrategy::FreeTokenStats);
    }

    #[test]
    fn every_backend_requests_process_group_ownership() {
        assert!(BackendKind::LlamaCpp.capabilities().process_group);
        assert!(BackendKind::Vllm.capabilities().process_group);
        assert!(BackendKind::NInfer.capabilities().process_group);
        assert!(BackendKind::FreeToken.capabilities().process_group);
        assert!(BackendKind::Strata.capabilities().process_group);
        assert!(BackendKind::Edge0.capabilities().process_group);
    }

    #[test]
    fn strata_requires_loaded_boolean_and_advertises_only_qualified_capabilities() {
        let c = BackendKind::Strata.capabilities();
        let r = BackendKind::Strata.spec().readiness.http().unwrap();
        assert_eq!(r.required_json_fields, &[("status", "ok")]);
        assert_eq!(r.required_json_bool_fields, &[("loaded", true)]);
        assert_eq!(
            r.restore_idle,
            Some(HttpIdleProbe {
                path: "/status",
                required_json_bool_fields: &[("busy", false)],
            })
        );
        assert_eq!(r.timeout, std::time::Duration::from_secs(1_800));
        assert_eq!(c.slots_path, None);
        assert!(c.prompt_cache);
        assert!(!c.context_probe && !c.restart_modes);
        // `/metrics` carries live rates, totals and a record of each finished request.
        assert_eq!(c.telemetry, TelemetryStrategy::StrataMetrics);
    }

    #[test]
    fn artifact_policies_accept_the_shapes_their_engines_read() {
        let root = crate::testkit::TempDir::new("backend-artifacts");
        let file = root.write("model.gguf", b"model");
        let directory = root.join("model.ftw");
        let missing = root.join("missing");
        std::fs::create_dir(&directory).unwrap();

        assert!(BackendKind::LlamaCpp.artifact_available(None, &file));
        assert!(!BackendKind::LlamaCpp.artifact_available(None, &directory));
        assert!(BackendKind::NInfer.artifact_available(None, &file));
        assert!(!BackendKind::NInfer.artifact_available(None, &directory));
        assert!(BackendKind::Vllm.artifact_available(Some("org/model"), &missing));
        assert!(!BackendKind::Vllm.artifact_available(None, &missing));
        assert!(BackendKind::FreeToken.artifact_available(None, &directory));
        assert!(BackendKind::FreeToken.artifact_available(None, &file));
        let wrong = root.write("tokens.bin", b"model");
        assert!(!BackendKind::FreeToken.artifact_available(None, &wrong));
        assert!(!BackendKind::FreeToken.artifact_available(None, &missing));
    }

    /// The knob of `kind` that writes `option` as a start argument, by its name.
    fn knob_writing(kind: BackendKind, option: &str) -> Option<&'static str> {
        kind.spec()
            .knobs
            .iter()
            .find(|decl| decl.flags.contains(&option))
            .map(|decl| decl.knob.name())
    }

    /// Every `(option, knob)` of `kind` where a declared request field and a knob row name the
    /// same start argument. R-13 forbids the pair: a word the engine reads on the request has no
    /// flag that states it at the start, so no typed render of a profile can produce one, and the
    /// launch's refusal of the argument has nothing to collide with.
    fn fields_written_as_options(kind: BackendKind) -> Vec<(&'static str, &'static str)> {
        kind.capabilities()
            .request_fields
            .iter()
            .flat_map(|field| field.options)
            .filter_map(|option| knob_writing(kind, option).map(|knob| (*option, knob)))
            .collect()
    }

    /// R-13: vLLM reads the thinking budget on the **request**, under its own word, and declares
    /// the arguments that would fix it for every request — the ones its parser reads, `_` for `-`
    /// in a long option — so that the adapter can refuse them. The engine declares no knob row for
    /// the word, on any kind: the budget is not a setting a launch states.
    #[test]
    fn the_thinking_budget_is_a_request_field_not_a_start_argument() {
        assert_eq!(
            BackendKind::Vllm.capabilities().request_fields,
            &[RequestField {
                word: "thinking_token_budget",
                options: &["--thinking-token-budget", "--thinking_token_budget"],
            }][..]
        );
        for kind in BackendKind::ALL {
            if kind != BackendKind::Vllm {
                assert!(
                    kind.capabilities().request_fields.is_empty(),
                    "{} declares a request field",
                    kind.as_str()
                );
            }
            assert_eq!(
                fields_written_as_options(kind),
                Vec::new(),
                "{} writes a declared request field as a start argument",
                kind.as_str()
            );
        }
    }
}
