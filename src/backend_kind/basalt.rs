//! What the Basalt kind declares about its engine: `basalt serve`, the Python server of a fork of
//! Strata, which starts the Basalt engine on a loopback port of its own and answers the OpenAI and
//! the Anthropic APIs. Every value is read off the upstream documents of the pinned release
//! v0.5.5 (`README.md`, `docs/platforms.md`, `docs/running.md`, `docs/model-file.md`,
//! `docs/configuration/index.md`, `docs/models/`):
//!
//! - **One file.** `docs/model-file.md` and the `model` row of `docs/configuration/index.md`
//!   ("The `.basalt` file: weights, tokenizer, chat template, drafter, vision projector and
//!   default sampling"): a model is one file, and `docs/running.md` says "Nothing is unpacked from
//!   the model file", so the artifact is a file with no members and the picture reader needs no
//!   file of its own.
//! - **Start.** `docs/configuration/index.md` ("How settings are given"):
//!   `bin/basalt serve MODEL.basalt [--python PY] [options]`, the model positional. `host` (default
//!   `127.0.0.1`) and `port` (default `8080`) are server options; `alias` is the model name the API
//!   reports.
//! - **Readiness.** Measured on a real 0.4.1 server, and `docs/running.md`: the page is up at once,
//!   the model loads behind it, and `GET /health` answers `{"status": "ok", "loaded": false,
//!   "loading": true, "percent": 8, …}` while it loads, so readiness is `loaded` true and never
//!   `status` alone. A load that fails ends the server, with the requests that waited answered 503.
//! - **The model's name.** A request that names another model is refused with 404
//!   `model_not_found` (measured on a real 0.4.1 server), so the adapter always passes `--alias`,
//!   and the served model id of the row is what the port answers.
//! - **Cards.** `docs/platforms.md` ("Linux x64 and Windows x64, NVIDIA Blackwell (sm_120)") and
//!   `docs/configuration/gpus.md` ("a card that is not Blackwell stops the start with an error"):
//!   the engine runs on one NVIDIA card of compute capability 12.0 and on nothing else, which is
//!   [`FIT_BASALT`]'s gate, the recipe's ([`BASELINE_CARD`]) and [`BASELINE_PROFILE`]'s.
//! - **Caches.** The engine parks conversations in RAM and on disk (`conversation-cache-mib`,
//!   `conversation-cache-disk-mib`) by its own rule, and gives no contract for the parked
//!   conversations to a supervisor: as Edge0 declares, the product saves nothing into this engine
//!   and reads nothing back.
//!
//! A leaf of the catalog, like the rest of `backend_kind`.

use super::BackendKind;
use super::artifacts::ArtifactArguments;
use super::capabilities::{
    ArtifactPolicy, BackendCapabilities, DefaultSlots, HttpReadiness, LISTEN_ON_LOOPBACK,
    NO_LAUNCH_HOOKS, Overload, ParallelSlotsCapability, SlotContext,
};
use super::engine::{EngineFamily, EngineSpec, ReadinessSpec};
use super::fit_rules::{ExpertsRule, FitRule, KnobField, PackRule};
use super::knobs::{Bound, Cond, Knob, KnobDecl, KvEngineRules, RowKey, Rule, Test, ValueRule};
use super::profile::{EngineProfile, GpuNeed, GpuVendor, ModelFormat, ThroughputFocus};
use super::telemetry::TelemetryStrategy;
use super::vision::VisionSwitch;

/// The ending of a Basalt model file, from `docs/configuration/index.md` ("The `.basalt` file").
/// One file, read in place: `docs/running.md` ("Nothing is unpacked from the model file").
pub(crate) const BASALT_PACK_SUFFIX: &str = ".basalt";

/// What a line of `basalt serve` starts with when it is the engine's refusal of a start. Measured
/// on a real 0.4.1 server whose sessions did not fit the card: `[server] error: qwen35: 4
/// session(s) of 65536 cells need 11931 MiB, 13677 MiB are free; lower --max-context or
/// --parallel`, and the process ends with status 1. The text behind the prefix is the reason a
/// person is shown (`refusal`).
pub(crate) const REFUSAL_PREFIX: &str = "[server] error:";

/// The largest `uint32` a Basalt option takes.
const U32_MAX: u64 = u32::MAX as u64;

/// The editor's per-request limit. DeepSeek documents 1,048,576 positions and Flash-Next was
/// served at that length with YaRN on 2026-11-18. Basalt's server divides the aggregate before
/// the engine checks its model-specific bounds (`serve/config.py::parse_settings`).
const MAX_CONTEXT_MAX: u64 = 1_048_576;

/// The most requests Basalt serves at once: the `parallel` row of `docs/configuration/index.md`
/// (0.6.0 accepts up to 64 on Inkling; each pack has its own limit).
const MAX_SLOTS: u64 = 64;

/// The least `--vram-reserve-mib` takes: "MiB, at least 256 (128 on Linux)"
/// (`docs/configuration/index.md`), and `docs/running.md` ("`--vram-reserve-mib` below 256 is
/// refused on Windows and WSL2 (128 on Linux)"). The smaller floor is the row's, because a row is
/// the same file on both systems; the engine answers a Windows row below 256 with its own line.
pub(crate) const RESERVE_MIN_MIB: u64 = 128;

/// `auto`, or a whole number of at least one: the `expert-cache` row ("`auto` or a count | `auto`
/// | Expert blobs kept in VRAM. `auto` takes what fits after weights, session and reserve").
const AUTO_OR_POSITIVE: ValueRule = ValueRule::AnyOf(&[
    ValueRule::OneOf(&["auto"]),
    ValueRule::UInt {
        min: 1,
        max: Some(U32_MAX),
    },
]);

/// The words of the `kv` row of `docs/configuration/index.md`, all three models together: "Flash-Next:
/// `fp16`, `int8`, `q4_0`, `k8v4`; DeepSeek: `fp8`, `fp16`; Qwen3.8-27B: `fp16`, `int8`". The row
/// also says "A model refuses the other's values", so a model's own words are the engine's gate.
const KV_WORDS: &[&str] = &["fp16", "int8", "q4_0", "k8v4", "fp8"];

/// The words of the `vision` row ("`off`, `dynamic`, `cpu`, GPU number | `off`"), plus the number
/// of a card, which is text the engine reads.
const VISION_WORDS: &[&str] = &["off", "dynamic", "cpu"];

/// The word the product writes when it turns a pack's pictures on: `dynamic`, the mode of
/// `docs/running.md` that runs the encoder "inside the engine, on the main GPU" and costs "none at
/// rest (0.85 GiB pinned RAM)" — the only mode that needs no file, no sidecar and no card memory,
/// and the mode `docs/models/qwen38-27b.md` names for the 27B (`--vision dynamic`).
pub(crate) const VISION_ON: &str = "dynamic";

/// The word that turns pictures off, the engine's own default ("`off` … Default | `off`").
pub(crate) const VISION_OFF: &str = "off";

/// The compute capability, major and minor, of the one card architecture the engine runs on:
/// NVIDIA Blackwell, 12.0 (`docs/platforms.md`, "Linux x64 and Windows x64, NVIDIA Blackwell
/// (sm_120)"; `docs/configuration/gpus.md`, "a card that is not Blackwell stops the start with an
/// error"). The install recipe and the pair recommendation both read it through
/// [`BackendKind::card_architecture`].
pub(crate) const COMPUTE_CAP: (u8, u8) = (12, 0);

/// The model file, positional: `bin/basalt serve MODEL.basalt [options]`
/// (`docs/configuration/index.md`). No option names it, and nothing beside it is read: the file
/// holds the tokenizer, the template, the drafter and the projector
/// (`docs/model-file.md`, `docs/running.md`).
pub(crate) const BASALT_ARTIFACTS: ArtifactArguments = ArtifactArguments {
    model_options: &[],
    model_position: Some(1),
    additional: &[],
};

/// Basalt splits one model over the card and system memory, as Strata does, with the engine's own
/// words: `--expert-cache auto` ("Expert blobs kept in VRAM. `auto` takes what fits after weights,
/// session and reserve"), `--vram-reserve-mib` ("VRAM kept free on the main card … 700"),
/// `--kv-resident` ("Keep N cells of KV in VRAM and the rest in pinned RAM").
///
/// The experts the card does not hold are copied into RAM and **fall back** when the RAM is short:
/// "`resident-experts` … Keep experts the GPU does not hold in page-locked RAM. Falls back to a
/// file mapping when RAM is short" (`docs/configuration/index.md`), and `docs/models/qwen38-flash-next.md`
/// prints `RAM floor X GiB of N GiB free` "when experts stay on the SSD". So the rule is the
/// mapping's, not the arena's: the RAM need is counted and nothing is refused for it.
/// `--mmap-experts` ("Use a file mapping instead of the RAM copy") is that mode stated up front.
///
/// The pack needs no draft-head term: the drafter is inside the model file
/// (`docs/configuration/index.md`, the `model` row), and no word of the pack names a per-layer
/// embedding table, so `ple_io` is `None`.
///
/// `.basalt` packs carry context metadata, but the weight sections are not weighed, so the parts
/// are unknown and every row's verdict reads `unknown`, as for a row whose artifact the fit cannot
/// weigh. The card the file cannot be asked about is refused by the install recipe
/// (`product::recipes::basalt`), and this profile names its maker.
pub(crate) const FIT_BASALT: PackRule = PackRule {
    expert_cache: Some(KnobField::new(Knob::Placement, "expert_cache")),
    kv_resident: Some(KnobField::new(Knob::Kv, "resident_tokens")),
    reserve: KnobField::new(Knob::Placement, "vram_reserve_mib"),
    default_reserve_mib: Some(700),
    experts: ExpertsRule::FileCache,
    ple_io: None,
    draft_head: None,
    unplaced: &[],
    // Nobody has measured Basalt's host process beside the parts the rule sums; 0 is the figure of
    // an engine nobody measured.
    engine_host_mib: 0,
};

/// One NVIDIA card, CUDA 13 (Linux x86-64 and Windows x64): `docs/platforms.md`. A model is one
/// `.basalt` file, so no GGUF and no prepared pack. The headline is the routed experts of the MoE
/// models in system RAM (`docs/models/qwen38-flash-next.md`: "the main card's cache holds the most
/// routed ones, system RAM the rest").
const BASELINE_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Required,
    vendors: &[GpuVendor::Nvidia],
    focus: ThroughputFocus::MoeOffload,
    models: ModelFormat::Own,
};

/// How many requests Basalt runs at once, and what a full server does with one more: the slots
/// rows of `docs/configuration/index.md`, and `docs/running.md`, which leaves a request that
/// arrives during a load waiting and answers it 503 only when the load fails. No slot is addressed
/// from a request, and no documented engine behaviour turns off with a second slot.
const BASALT_SLOTS: ParallelSlotsCapability = ParallelSlotsCapability {
    flags: SLOT_COUNT_FLAGS,
    single_slot_value: 1,
    // The same 1..64 as `MAX_SLOTS` above, in the type the slots table keeps its count in.
    max_slots: Some(64),
    default_when_absent: Some(DefaultSlots {
        count: 1,
        forces_unified_kv: false,
    }),
    pin: false,
    overload: Overload::Queue,
    disables: &[],
};

pub(crate) const LEGACY_SLOT_COUNT: &str = "--parallel";
pub(crate) const SLOT_COUNT: &str = "--max-running";
pub(crate) const SLOT_COUNT_FLAGS: &[&str] = &[LEGACY_SLOT_COUNT, SLOT_COUNT];

/// With this server option each slot holds a full independent copy of the context.
pub(crate) const FULL_CONTEXT: &str = "--slot-full-context";
/// Release 0.6 enables model-specific pooling or fixes one full context per slot.
pub(crate) const KV_POOL: &str = "--kv-pool";
pub(crate) const NO_KV_POOL: &str = "--no-kv-pool";
/// Release 0.8 takes the pool flag's value: `on` shares it, and `full` holds a whole context
/// per slot from start, the mode earlier releases spell `--no-kv-pool`.
pub(crate) const KV_POOL_VALUE_ON: &str = "on";
pub(crate) const KV_POOL_VALUE_FULL: &str = "full";

const BASALT_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    // `docs/configuration/sampling.md` reads `reasoning_effort` among the request's fields.
    sample_thinking: super::SampleThinking::Effort,
    // No HTTP unload is documented for the server: the only documented word for a model's life is
    // `idle-unload`, a seconds option of a model entry.
    http_shutdown: None,
    // `docs/running.md` names `/slots` among the endpoints of the stats page, and its 0.4.1
    // changelog its rows ("rows are the engine's slots"), and `docs/probe.md` gives no fields of
    // the document; the product reads llama.cpp's shape, which is not declared here.
    slots_path: None,
    // The engine keeps its own conversation checkpoints (`prompt-cache`,
    // `conversation-cache-mib`, `conversation-cache-disk-mib`) and states no contract for a
    // supervisor to save a conversation into it or read one back, as Edge0 declares.
    prompt_cache: false,
    conversation_cache: false,
    parallel_slots: Some(BASALT_SLOTS),
    // Basalt serve 0.4.1, serve/config.py::parse_settings and slot_share.
    slot_context: SlotContext::SplitOrReplicated {
        count_flags: SLOT_COUNT_FLAGS,
        full_context_flag: FULL_CONTEXT,
        min_per_slot: 256,
    },
    single_slot_flags: &[],
    runtime_written_options: &[],
    prompt_cache_writeback: false,
    artifact_policy: ArtifactPolicy::RequiredFile,
    artifact_arguments: BASALT_ARTIFACTS,
    // No context probe: `basalt-probe` measures a card for the engine's own setting choices
    // (`docs/probe.md`), it does not search a reachable context.
    context_probe: false,
    restart_modes: false,
    // The server is a Python process that starts the engine beside it (`docs/running.md` names
    // the engine's log below the server's folder); the group owns both.
    process_group: true,
    weights_in_vram: false,
    gpu_layer_offload: false,
    fit: FitRule::Pack(FIT_BASALT),
    // The server serves `/metrics` of its own (`docs/running.md`, the stats page): the live rates,
    // the cumulative figures and the newest finished requests, under the engine's field names.
    telemetry: TelemetryStrategy::BasaltMetrics,
    request_fields: &[],
    profile: BASELINE_PROFILE,
    kernel_jit: None,
    // No completeness tool: `basalt-probe` probes the machine, and the file is read in place.
    inspect: None,
    // "`vision` | entry | `off`, `dynamic`, `cpu`, GPU number | `off` | Image input … All of them
    // read the projector in place from the model file's `vision/mmproj` section"
    // (`docs/running.md`): one flag with a word of its own, no projector file, no reader to
    // install.
    vision: VisionSwitch::FlagWithValue {
        flag: "--vision",
        on: VISION_ON,
        off: VISION_OFF,
    },
    rope_original_fixed: None,
};

/// The Basalt options that are knobs: the four a person sets on the page (the memory of the
/// context, the precision of its cache, how many requests run at once, which cards), the three the
/// placement is read from ([`FIT_BASALT`]) and the word that opens the thinking. Every flag is a
/// name the documents print, and nothing else is a knob: the drafting, the prefill, the RoPE and
/// the sampling defaults of `docs/configuration/index.md` are the engine's and the model file's,
/// and a row that wants one writes it in its own arguments.
const BASALT_KNOBS: &[KnobDecl] = &[
    // The memory of one request. The adapter writes `--max-context` itself, from the row's
    // `context`: "`max-context` | engine | tokens | 8192 | Longest context. Shared by `parallel`
    // slots. The KV cache grows with it." The flag is here so that the command the adapter built
    // reads back, and the row's key (or `profile.context_per_slot`) is where the figure is read
    // and edited.
    KnobDecl {
        row_key: Some(RowKey::Context),
        ..KnobDecl::new(
            Knob::Slots,
            "ceiling",
            &["--max-context"],
            ValueRule::UInt {
                min: 1,
                max: Some(MAX_CONTEXT_MAX),
            },
        )
    },
    // How many requests are served at once, and the KV each of them is promised.
    KnobDecl::new(
        Knob::Slots,
        "count",
        SLOT_COUNT_FLAGS,
        ValueRule::UInt {
            min: 1,
            max: Some(MAX_SLOTS),
        },
    ),
    // The precision of the cache: the words of all three models, whose own refusals are the gate.
    KnobDecl::new(Knob::Kv, "dtype", &["--kv"], ValueRule::OneOf(KV_WORDS)),
    // Cells of the cache kept on the card, the rest in pinned RAM: the `kv-resident` row of
    // `docs/configuration/index.md` takes "cells (Flash-Next: min 20,480) or `0`" with `0` as its
    // default, and `docs/changelog/0.4.1.md` bounds a nonzero figure by the context ("decode reads
    // every position past N over the bus"), so the value is 0 or a figure at most the context.
    KnobDecl {
        follows_context: true,
        ..KnobDecl::new(
            Knob::Kv,
            "resident_tokens",
            &["--kv-resident"],
            ValueRule::AnyOf(&[
                ValueRule::UInt {
                    min: 0,
                    max: Some(0),
                },
                ValueRule::UIntAtMostContext,
            ]),
        )
    },
    // The cards, as `nvidia-smi` numbers them: `"0"`, `"0,1"`, `"auto"`, the first the main card
    // (`docs/configuration/gpus.md`). The list is a word the engine reads.
    KnobDecl::new(Knob::Placement, "cards", &["--gpu"], ValueRule::NonEmpty),
    // Expert blobs kept in VRAM: `auto`, or a count.
    KnobDecl::new(
        Knob::Placement,
        "expert_cache",
        &["--expert-cache"],
        AUTO_OR_POSITIVE,
    ),
    // The VRAM the engine leaves free on the main card.
    KnobDecl::new(
        Knob::Placement,
        "vram_reserve_mib",
        &["--vram-reserve-mib"],
        ValueRule::UInt {
            min: RESERVE_MIN_MIB,
            max: Some(U32_MAX),
        },
    ),
    // The opt-out of the RAM copy of the experts, which is the mode the engine falls back to when
    // the RAM is short; a switch, as the table's "switch" type says.
    KnobDecl::new(
        Knob::Placement,
        "mmap_experts",
        &["--mmap-experts"],
        ValueRule::Flag,
    ),
    // The level of the thinking for the requests that name none: the `reasoning-effort` row
    // ("`none`, `low`, `medium`, `high`, `xhigh` or `max`"). The page's `off` is the engine's
    // `none`; its highest level is a word the engine reads.
    KnobDecl {
        words: &[("off", "none")],
        ..KnobDecl::new(
            Knob::Reasoning,
            "effort",
            &["--reasoning-effort"],
            ValueRule::OneOf(&["none", "low", "medium", "high", "xhigh", "max"]),
        )
    },
    // Images, in the row's arguments: the word of the `vision` row, a card number included.
    KnobDecl::new(
        Knob::Vision,
        "enabled",
        &["--vision"],
        ValueRule::AnyOf(&[ValueRule::OneOf(VISION_WORDS), ValueRule::Text]),
    ),
];

/// The constraints the documents state between the options:
///
/// - `docs/configuration/index.md`, the `kv` row: "`k8v4` keeps K int8 and V 4-bit … not with
///   `kv-resident`".
/// - `docs/changelog/0.4.1.md`, `--kv-resident`: "decode reads every position past N over the
///   bus", of a context of `--max-context` positions: a figure above it streams nothing.
const BASALT_RULES: &[Rule] = &[
    // The ids are the ones the repository already uses for these two shapes: `R-03` for two
    // settings of one launch that cannot both stand, `R-15` for a figure bounded by the context
    // (`llama_cpp_knobs`, `strata_knobs`).
    Rule::Excludes {
        id: "R-03",
        a: Cond::field(Knob::Kv, "dtype", Test::In(&["k8v4"])),
        b: Cond::field(Knob::Kv, "resident_tokens", Test::Set),
        why: "`--kv k8v4` is not with `--kv-resident`",
    },
    Rule::Range {
        id: "R-15",
        knob: Knob::Kv,
        field: "resident_tokens",
        when: None,
        // Zero is the row's own default (nothing resident), so the floor is zero and the ceiling is
        // the context.
        min: Some(Bound::Value(0)),
        max: Some(Bound::Context),
        below: false,
        multiple_of: None,
        why: "`--kv-resident` streams the positions past N, of the launch's `--max-context`",
    },
];

/// Basalt keeps its own wire id and family: `basalt serve` is a program of its own, with the model
/// positional and its own flags.
pub(super) static BASALT_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::Basalt,
    family: EngineFamily::Basalt,
    variant: None,
    label: "Basalt",
    project_url: Some("https://github.com/jesdga95/basalt"),
    caps: BASALT_CAPABILITIES,
    readiness: ReadinessSpec::Http(HttpReadiness {
        path: "/health",
        // The server's own console line when its page is up: `[server] ready
        // http://127.0.0.1:PORT/v1 openai+anthropic` (measured on a real 0.4.1 server).
        ready_marker: "[server] ready",
        // Measured on a real 0.4.1 server: `GET /health` answers
        // `{"status": "ok", "loaded": false, "loading": true, "percent": 8, …}` **while the model
        // still loads**, and the page is up at once (`docs/running.md`: the model loads behind it,
        // a load that fails ends the server and the requests that waited get 503). So `loaded` is
        // the readiness, never `status` alone, and no string field of the document says it.
        required_json_fields: &[],
        required_json_bool_fields: &[("loaded", true)],
        // The same flag is watched after the start: after a ready launch it states that the model
        // is still in place. `idle-unload` and `idle-sleep` (the only documented words that take a
        // model out, and `idle-sleep` not the 27B's) are model-entry options this product never
        // writes, so a `loaded: false` after ready is the model gone, not a mode.
        monitor_after_ready: true,
        restore_idle: None,
        // Measured on an RTX 5090: the 27B pack reports `loading cuda0 18.4 / 18.4 GiB` and is
        // ready in about 6 s; the Flash-Next pack reads 27.5 GiB to the card and 40.3 GiB to RAM
        // from a 122.6 GiB file. The wait is the minutes of a large model read, not the seconds of
        // the 27B.
        timeout: std::time::Duration::from_secs(600),
    }),
    artifacts: BASALT_ARTIFACTS,
    listen: LISTEN_ON_LOOPBACK,
    launch: NO_LAUNCH_HOOKS,
    features: &[],
    knobs: BASALT_KNOBS,
    // The adapter keeps the list of options it writes itself (`backends::basalt::RESERVED_OPTIONS`),
    // as every adapter but the two Strata ones does.
    reserved: &[],
    rules: BASALT_RULES,
    file_rules: &[],
    // No table of bytes per element: every figure the documents give is one model's, over that
    // model's layers (`docs/models/qwen38-27b.md`: "8.7 GiB at 262,144 positions in `int8`";
    // `docs/configuration/index.md`: 1,056 and 816 bytes per cell for Flash-Next, 920 and 3,200
    // per position for DeepSeek). One engine table would be a figure three models do not share,
    // and no section of a `.basalt` file is read to work one out.
    kv_types: &[],
    kv_rules: KvEngineRules::NONE,
    long_option_underscores: false,
    long_option_prefixes: false,
    variant_rule: None,
    telemetry_schemas: &[],
    qualified_versions: &[],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::vision::VisionSwitch;

    #[test]
    fn basalt_is_its_own_family_with_its_wire_id() {
        let spec = BackendKind::Basalt.spec();
        assert_eq!(spec.family, EngineFamily::Basalt);
        assert_eq!(spec.variant, None);
        assert_eq!(BackendKind::Basalt.as_str(), "basalt");
        assert_eq!("basalt".parse::<BackendKind>(), Ok(BackendKind::Basalt));
        assert_eq!(
            serde_json::to_string(&BackendKind::Basalt).unwrap(),
            r#""basalt""#
        );
    }

    /// The server answers `/health` while the pack is still being read, with `loaded` false
    /// (`{"status":"ok","loaded":false,"loading":true,"percent":8}` measured on an RTX 5090), so
    /// the wait is on `loaded` and never on `status`, and it keeps watching: the engine can be told
    /// to unload an idle model, which is the model gone and not a mode.
    #[test]
    fn it_waits_for_the_pack_to_be_loaded_and_keeps_watching_it() {
        let readiness = BackendKind::Basalt.spec().readiness.http().unwrap();
        assert_eq!(readiness.path, "/health");
        assert_eq!(readiness.ready_marker, "[server] ready");
        assert_eq!(readiness.required_json_bool_fields, &[("loaded", true)]);
        assert!(readiness.required_json_fields.is_empty());
        assert!(readiness.monitor_after_ready);
        assert_eq!(readiness.timeout, std::time::Duration::from_secs(600));
    }

    /// What the engine is not asked to do: no HTTP unload and no cache contract for the supervisor
    /// to write a conversation into (the engine keeps its own checkpoints, as Edge0 declares). Its
    /// request figures are read, from the `/metrics` of its server.
    #[test]
    fn it_declares_no_cache_contract_no_unload_and_reads_its_metrics_page() {
        let caps = BackendKind::Basalt.capabilities();
        assert_eq!(caps.http_shutdown, None);
        assert!(!caps.conversation_cache);
        assert!(!caps.prompt_cache);
        assert!(!caps.prompt_cache_writeback);
        assert_eq!(caps.telemetry, TelemetryStrategy::BasaltMetrics);
        assert_eq!(caps.telemetry.source(), Some("basalt-metrics"));
        assert!(caps.process_group);
        assert!(!caps.weights_in_vram);
        assert!(!caps.context_probe);
        assert_eq!(caps.slots_path, None);
        assert_eq!(caps.artifact_policy, ArtifactPolicy::RequiredFile);
    }

    /// The model is the file named after `serve`, and nothing beside it: the pack carries the
    /// tokenizer, the template, the drafter and the projector, so no second artifact and no
    /// `--mmproj` of any engine.
    #[test]
    fn the_model_is_the_pack_file_named_after_serve() {
        let args = vec![
            "serve".to_owned(),
            format!("models/Quasar{BASALT_PACK_SUFFIX}"),
            "--alias".to_owned(),
            "quasar".to_owned(),
        ];
        let caps = BackendKind::Basalt.capabilities();
        assert!(caps.artifact_arguments.model_options.is_empty());
        assert!(caps.artifact_arguments.additional.is_empty());
        assert_eq!(
            caps.artifact_arguments
                .model_artifact(&args)
                .unwrap()
                .map(str::to_owned),
            Some(format!("models/Quasar{BASALT_PACK_SUFFIX}"))
        );
        let mut no_pack = args;
        no_pack.remove(1);
        assert!(
            caps.artifact_arguments
                .validate(&no_pack, caps.artifact_policy, "quasar")
                .is_err()
        );
    }

    fn knob(field: &str) -> &'static KnobDecl {
        BASALT_KNOBS
            .iter()
            .find(|decl| decl.field == field)
            .unwrap_or_else(|| panic!("no knob `{field}`"))
    }

    /// The memory is the row's `context`, which the adapter writes as `--max-context`; the figure
    /// is bounded by the largest document (`docs/models/deepseek41.md`: "1,024 to 1,048,576"),
    /// the model page can narrow that range using the pack’s native context.
    #[test]
    fn the_memory_is_the_rows_context_within_the_largest_documented_ceiling() {
        let memory = knob("ceiling");
        assert_eq!(
            (memory.knob, memory.flags),
            (Knob::Slots, &["--max-context"][..])
        );
        assert_eq!(memory.row_key, Some(RowKey::Context));
        for accepted in ["1", "8192", "262144", "1048576"] {
            assert!(memory.value.accepts(accepted, 0), "{accepted}");
        }
        for refused in ["0", "-1", "1048577", "auto", ""] {
            assert!(!memory.value.accepts(refused, 0), "{refused}");
        }
    }

    /// `--parallel` takes 1..64 and one slot is the default; the engine's word is the same word
    /// llama.cpp spells `-np`, which this command line refuses.
    #[test]
    fn the_server_accepts_up_to_64_slots_and_the_model_sets_its_own_limit() {
        let slots = BASALT_SLOTS;
        assert_eq!(slots.flags, &["--parallel", "--max-running"]);
        assert_eq!(slots.single_slot_value, 1);
        assert_eq!(slots.max_slots, Some(64));
        assert_eq!(slots.default_when_absent.map(|d| d.count), Some(1));
        let count = knob("count");
        assert!(count.value.accepts("64", 0));
        assert!(!count.value.accepts("65", 0));
        assert!(!count.value.accepts("0", 0));
    }

    /// The thinking levels are the engine's own words, and the page's `off` is the engine's `none`
    /// (`docs/configuration/index.md`, the `reasoning-effort` row).
    #[test]
    fn the_thinking_levels_are_the_engines_words_and_off_means_none() {
        let effort = knob("effort");
        assert_eq!(effort.knob, Knob::Reasoning);
        assert_eq!(effort.flags, &["--reasoning-effort"]);
        assert_eq!(effort.engine_word("off"), "none");
        assert_eq!(effort.engine_word("xhigh"), "xhigh");
        for level in ["none", "low", "medium", "high", "xhigh", "max"] {
            assert!(effort.value.accepts(level, 0), "{level}");
        }
        for refused in ["off", "on", ""] {
            assert!(!effort.value.accepts(refused, 0), "{refused}");
        }
    }

    /// The cache words are the ones the three published models take, and the reserve has the
    /// Linux floor the option row states.
    #[test]
    fn the_cache_words_and_the_reserve_floor_come_from_the_option_rows() {
        let kv = knob("dtype");
        assert_eq!(kv.flags, &["--kv"]);
        for word in KV_WORDS {
            assert!(kv.value.accepts(word, 0), "{word}");
        }
        assert!(!kv.value.accepts("q8_0", 0), "a GGUF cache word");
        let reserve = knob("vram_reserve_mib");
        assert_eq!(reserve.flags, &["--vram-reserve-mib"]);
        assert!(reserve.value.accepts(&RESERVE_MIN_MIB.to_string(), 0));
        assert!(!reserve.value.accepts(&(RESERVE_MIN_MIB - 1).to_string(), 0));
    }

    /// `--kv-resident` takes the row’s own default `0` and any figure up to the context, and no
    /// figure past it: "cells (Flash-Next: min 20,480) or `0` | 0"
    /// (`docs/configuration/index.md`, the `kv-resident` row).
    #[test]
    fn resident_cache_cells_take_zero_or_a_figure_up_to_the_context() {
        let resident = knob("resident_tokens");
        assert_eq!(resident.flags, &["--kv-resident"]);
        assert!(resident.value.accepts("0", 8192), "the documented default");
        assert!(
            resident.value.accepts("20480", 262_144),
            "the Flash-Next floor"
        );
        assert!(
            resident.value.accepts("262144", 262_144),
            "the context itself"
        );
        assert!(
            !resident.value.accepts("262145", 262_144),
            "a figure past the context streams nothing"
        );
        assert!(!resident.value.accepts("-1", 8192));
    }

    /// Images are one flag with a word of the engine's own, and the encoder stands on no card of
    /// its own at rest: the projector is read in place from the model file.
    #[test]
    fn pictures_are_one_flag_with_a_word_and_no_reader_of_their_own() {
        let vision = BackendKind::Basalt.capabilities().vision;
        assert_eq!(
            vision,
            VisionSwitch::FlagWithValue {
                flag: "--vision",
                on: VISION_ON,
                off: VISION_OFF,
            }
        );
        assert!(vision.adds_nothing_to_the_card());
        assert!(!vision.reader_on_processor());
        assert!(!vision.reader_on_demand());
        let enabled = knob("enabled");
        for word in VISION_WORDS {
            assert!(enabled.value.accepts(word, 0), "{word}");
        }
        assert!(
            enabled.value.accepts("1", 0),
            "a card number is a word of the same option"
        );
    }
}
