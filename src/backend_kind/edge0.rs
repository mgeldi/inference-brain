//! What the Edge0 kind declares about its engine: `edge0-infer serve`, Edge0's launcher and API
//! proxy, which starts its `edge0-strata` engine (a fork of Strata with the latent-MoE kernels of
//! Edge0 145B and 120B) on a loopback port of its own and forwards the generation requests to it.
//!
//! The record is one table (`EDGE0_CAPABILITIES`) and one spec (`EDGE0_SPEC`), as for every kind
//! (`capabilities.rs`); it lives in its own file so that the tables of the other engines stay as
//! they are. Every value is read off the upstream documents of the pinned revision
//! (`edge0-infer/docs/edge0-145b.md`, `edge0-infer/docs/local-server.md`, `edge0-strata/EDGE0.md`):
//!
//! - **Readiness.** `serve` prints `Listening:` and opens its port only once edge0-strata has
//!   loaded the model. Its `/health` carries edge0-strata's own fields (`service`, `loaded`), and
//!   answers 503 once the engine has exited, so the loaded flag is watched after the start too.
//! - **Shutdown.** SIGINT or SIGTERM to `serve` stops acceptance, waits up to 60 s for forwarded
//!   requests and stops edge0-strata. Strata's `/unload` is not passed through, so no HTTP
//!   shutdown is declared; the process group (a Job on Windows) owns the engine below the proxy.
//! - **Telemetry.** edge0-strata's `/metrics` is passed through unchanged, so Strata's reader
//!   serves this kind as well.
//! - **Request.** Generation requests reach edge0-strata unchanged, so the request vocabulary is
//!   Strata's (`reasoning_effort` for the short sample).
//! - **Placement.** edge0-strata is Strata 0.1.55 underneath, so the fit is the Pack rule's over
//!   the folder's files ([`FitRule::Folder`], [`FIT_EDGE0`]): the skeleton, the dense layers, the
//!   D/U projection file `du=` picks and the MTP head on the card, the routed experts in the
//!   template's `--expert-cache auto` and the resident arena, the FP8 per-layer table read from
//!   the disk (`ple-io=direct`, the default) or locked in RAM (`ple-io=ram`). The engine's own
//!   placement words (`--vram-reserve-mib`, `--kv-resident`, `--mmap-experts`) are read out of
//!   `--strata-arg`.
//! - **Images.** The proxy forwards a picture to the engine unchanged and has no option for it. The
//!   engine reads one when the launch template of its directory (`edge0/models/edge0-145b.json`,
//!   `edge0-120b.json`) holds a `vision` object (`exe`, `mmproj`, `model`, `gpu`, `max_tokens`) and
//!   its command line carries `--vision`; the reader is a program of Strata's, not a file of the
//!   released folders, and `"gpu": false` keeps it on the processor. [`EDGE0_READER`] declares
//!   those pieces ([`VisionSwitch::ProjectorInTemplate`]).
//!
//! A leaf of the catalog, like the rest of `backend_kind`.

use super::BackendKind;
use super::artifacts::{ArtifactArguments, ArtifactOption};
use super::capabilities::{
    ArtifactPolicy, BackendCapabilities, HttpReadiness, LISTEN_ON_LOOPBACK, NO_LAUNCH_HOOKS,
    SlotContext,
};
use super::engine::{EngineFamily, EngineSpec, ReadinessSpec};
use super::fit_rules::{FitRule, FolderRule, PleIo};
use super::knobs::{Knob, KnobDecl, KvEngineRules, RowKey, ValueRule};
use super::profile::{EngineProfile, GpuNeed, GpuVendor, ModelFormat, ThroughputFocus};
use super::telemetry::TelemetryStrategy;
use super::vision::{TemplateReader, VisionSwitch};

/// The launcher's option that carries one word of the engine's own command line, behind which every
/// engine option travels (`--strata-arg --vram-reserve-mib --strata-arg 2048`).
pub(crate) const STRATA_ARG: &str = "--strata-arg";

/// The largest context `serve` takes: its `--context` is a positive integer of at most nine digits
/// (`serve_delegate_registry.cpp`, "--context must be a positive integer"), and edge0-infer passes
/// it on as the engine's `--max-context`. The engine states no smallest context of its own, so the
/// least is one token; the model's own largest is its header's, which the window reads from the
/// skeleton (`FolderRule::header_file`).
const EDGE0_CONTEXT_MAX: u64 = 999_999_999;

/// The files of a released model folder that every configuration needs, as
/// `edge0-infer/docs/edge0-145b.md` ("Model directory") lists them. The D/U projection file
/// (`latent_dense_q8.bin` or `latent_dense_q4.bin`) depends on `--model-option du=` and the
/// per-layer scales only on a Q3_K folder, so `edge0-infer inspect` judges those before a start
/// ([`EDGE0_INSPECT`]).
pub(crate) const EDGE0_MODEL_FILES: &[&str] = &[
    "model.json",
    "experts.bin",
    "labels.bin",
    "dense.bin",
    "index.txt",
    "native_experts.txt",
    "model-skeleton.gguf",
    "ple-fp8.gguf",
    "profile.bin",
    "mtp/dense.bin",
    "mtp/dense.txt",
    "mtp/experts.bin",
    "mtp/draft_vocab.bin",
    "tokenizer/vocab.json",
    "tokenizer/merges.txt",
];

/// The `model_name` a released folder states in its `model.json` that the pinned engine registers
/// (edge0-infer 0.2.0, `serve_delegate_registry.cpp`; the 145B and 120B tables of
/// `edge0-infer/docs/`): `-q3k` is the Q3_K folder, which also needs its per-layer scales
/// ([`EDGE0_SCALES_SUFFIX`]), `-fp4` the NVFP4 one. A folder that names another model is one the
/// engine does not run, and a download of it is refused before any large file.
pub(crate) const EDGE0_MODEL_NAMES: &[&str] = &[
    "edge0-145b-q3k",
    "edge0-145b-fp4",
    "edge0-120b-q3k",
    "edge0-120b-fp4",
];

/// The ending of a `model_name` that states the Q3_K release: only such a folder lists and requires
/// `scales/*.f32` (`edge0-infer inspect`).
pub(crate) const EDGE0_SCALES_SUFFIX: &str = "-q3k";

/// The files of an edge0-strata directory the launch contract names (`edge0-strata/EDGE0.md`,
/// "Launch contract with edge0-infer"): the contract version and the server it starts.
pub(crate) const EDGE0_STRATA_FILES: &[&str] = &["edge0/CONTRACT", "serve/server.py"];

const MODEL_HINT: &str = ". Use the released folder as provided (for example `Edge0-145B-q3k`); `edge0-infer inspect --model <folder> --json` lists what is missing";

/// The model folder, its engine directory and the engine's Python, as `serve` reads them.
pub(crate) const EDGE0_ARTIFACTS: ArtifactArguments = ArtifactArguments {
    model_options: &["--model"],
    model_position: None,
    additional: &[
        ArtifactOption {
            names: &["--model"],
            label: "Edge0 model folder",
            policy: ArtifactPolicy::RequiredDirectory,
            repeated: false,
            required_members: EDGE0_MODEL_FILES,
            members_hint: MODEL_HINT,
            executable: false,
        },
        ArtifactOption {
            names: &["--strata-dir"],
            label: "edge0-strata directory",
            policy: ArtifactPolicy::RequiredDirectory,
            repeated: false,
            required_members: EDGE0_STRATA_FILES,
            members_hint: "",
            executable: false,
        },
        ArtifactOption {
            names: &["--strata-python"],
            label: "edge0-strata Python",
            policy: ArtifactPolicy::RequiredFile,
            repeated: false,
            required_members: &[],
            members_hint: "",
            executable: true,
        },
    ],
};

/// The completeness check `edge0-infer` offers before a start: `inspect --model <folder> --json`
/// writes a report whose `ok` is true when the selected configuration is complete, with the
/// launch's own `--model-option` words, so the D/U choice is judged as the start will read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InspectCheck {
    /// The words before the model: the subcommand.
    pub(crate) command: &'static [&'static str],
    /// The words after the forwarded options: the report format.
    pub(crate) report: &'static [&'static str],
    /// The options of the launch the check repeats, with their values.
    pub(crate) forwarded: &'static [&'static str],
    /// The longest the check may take.
    pub(crate) deadline: std::time::Duration,
}

/// `edge0-infer inspect` (only `serve`, `chat` and `inspect` accept a 145B folder; `--digest` is
/// refused for it, so it is not asked). The check reads file sizes only, so 30 s is generous.
pub(crate) const EDGE0_INSPECT: InspectCheck = InspectCheck {
    command: &["inspect"],
    report: &["--json"],
    forwarded: &["--model", "--model-option"],
    deadline: std::time::Duration::from_secs(30),
};

/// The parts of a released 145B (or 120B) folder and the words that place them, read off the
/// launch template (`edge0-strata/edge0/models/edge0-145b.json`: `--expert-cache auto`, `--kv
/// int8`, `--mtp ${MODEL_DIR}/mtp`, `STRATA_EMBED_VRAM=1`, `STRATA_LATENT_U_GPU=1`) and edge0-strata's
/// help (`--kv int8` is 1,056 bytes per cell of each full-attention layer; `--ple-io direct` is the
/// default). The 145B skeleton has 12 full-attention layers (every 4th of 48), so a context token
/// costs 12 x 1,056 bytes on the card.
pub(crate) const FIT_EDGE0: FolderRule = FolderRule {
    model_option: "--model",
    model_options: "--model-option",
    engine_word: STRATA_ARG,
    header_file: "model-skeleton.gguf",
    card_files: &["model-skeleton.gguf", "dense.bin"],
    projection_key: "du",
    projection_files: &[("q8", "latent_dense_q8.bin"), ("q4", "latent_dense_q4.bin")],
    draft_files: &["mtp/dense.bin", "mtp/experts.bin"],
    expert_file: "experts.bin",
    table_file: "ple-fp8.gguf",
    table_key: "ple-io",
    table_default: PleIo::Direct,
    reserve_word: "--vram-reserve-mib",
    kv_resident_word: "--kv-resident",
    mapped_words: &["--mmap-experts", "--resident-experts"],
    default_reserve_mib: 512,
    kv_bytes_per_token: 12 * 1_056,
    state_mib: 256,
    engine_host_mib: EDGE0_ENGINE_HOST_MIB,
};

/// The picture reader of the engine, as `edge0-infer serve` leaves it to the engine's launch
/// template: the words of the row (`mmproj`, and `--vision` behind `--strata-arg`), the template
/// files of the two models that take a `vision` object, and Strata's reader program below the
/// engine directory (`edge0-strata/build/strata-vision`, the CPU reader of Strata 0.1.65, which no
/// Edge0 package ships). The text model it starts with is the skeleton of the model folder, and
/// `max_tokens` is the model card's own figure.
pub(crate) const EDGE0_READER: TemplateReader = TemplateReader {
    wrapper: STRATA_ARG,
    flag: "--vision",
    prefer: &["BF16", "F16"],
    engine_dir: "edge0-strata",
    program: "build/strata-vision",
    templates: &[
        "edge0/models/edge0-145b.json",
        "edge0/models/edge0-120b.json",
    ],
    text_model: FIT_EDGE0.header_file,
    max_tokens: 1_024,
};

/// The commit of edge0-strata's process beyond the arena and the card: measured on 2026-11-14 on an
/// RTX 5090 under Windows 11 (start profile, context 65536), the engine's peak private commit was
/// 73,346 MiB with the arena at 38,220 and the card holding 30,256, which leaves 4,870 MiB for the
/// host (its pinned conversation cache, the CUDA host context, the staging buffers).
const EDGE0_ENGINE_HOST_MIB: u64 = 4_800;

/// One NVIDIA card with CUDA 13 (Linux and Windows); the Metal build of upstream is not a host
/// Inference Brain installs for. The model is a released folder, not a GGUF file.
const EDGE0_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Required,
    vendors: &[GpuVendor::Nvidia],
    focus: ThroughputFocus::MoeOffload,
    models: ModelFormat::Own,
};

const EDGE0_CAPABILITIES: BackendCapabilities = BackendCapabilities {
    sample_thinking: super::SampleThinking::Effort,
    http_shutdown: None,
    slots_path: None,
    prompt_cache: false,
    conversation_cache: false,
    // Concurrent requests wait in edge0-strata's queue; the template sets no batch slots and the
    // proxy refuses none, so no slot count is published.
    parallel_slots: None,
    slot_context: SlotContext::Undivided,
    single_slot_flags: &[],
    runtime_written_options: &[],
    prompt_cache_writeback: false,
    artifact_policy: ArtifactPolicy::RequiredDirectory,
    artifact_arguments: EDGE0_ARTIFACTS,
    context_probe: false,
    restart_modes: false,
    process_group: true,
    weights_in_vram: false,
    gpu_layer_offload: false,
    fit: FitRule::Folder(FIT_EDGE0),
    telemetry: TelemetryStrategy::StrataMetrics,
    request_fields: &[],
    profile: EDGE0_PROFILE,
    kernel_jit: None,
    inspect: Some(&EDGE0_INSPECT),
    // `edge0-infer serve` forwards the request to the engine unchanged (the "images rejected" row of
    // `local-server.md` is the native server's, not a delegated model's), and the engine reads a
    // picture once its launch template names a reader: the reader is Strata's program, started by
    // the template's `vision` object, and the row's `mmproj` is its file.
    vision: VisionSwitch::ProjectorInTemplate(&EDGE0_READER),
    rope_original_fixed: None,
};

/// The options of `serve` that are knobs. The card (`cuda` or `cuda:<n>`, the default `cuda:0`);
/// the context, which the adapter writes from the row's `context` as `--context` (`serve` passes it
/// on as the engine's `--max-context`) and refuses in every source, so the flag is here for the
/// command to read back and the row's key is where the figure is read and edited; and the level of
/// thinking for the requests that name none. `serve` rejects its own `--thinking` for a delegated
/// model ("is not available for a delegated model"), but the engine under it reads
/// `--reasoning-effort` among the words it is given as the level of its config's `reasoning_effort`
/// (`serve/server.py`, `lift_reasoning_effort_arg`: `none`, `low`, `medium` or `high`, outside the
/// engine's own options), so the field is a word of `--strata-arg`. The other placement options
/// of the engine are read out of `--strata-arg` as well, by the fit rule and not as knobs, and
/// `--model-option` repeats with a key in its value (`du=q8`, `ple-io=direct`), which a knob row,
/// whose last occurrence counts, cannot read.
const EDGE0_KNOBS: &[KnobDecl] = &[
    KnobDecl::new(
        Knob::Placement,
        "device",
        &["--device"],
        ValueRule::NonEmpty,
    ),
    KnobDecl {
        row_key: Some(RowKey::Context),
        ..KnobDecl::new(
            Knob::Slots,
            "ceiling",
            &["--context"],
            ValueRule::UInt {
                min: 1,
                max: Some(EDGE0_CONTEXT_MAX),
            },
        )
    },
    // The page's `high` is the engine's top level: the engine has no `xhigh`, and a level of the
    // page that is the highest asks for it.
    KnobDecl {
        wrapper: Some(STRATA_ARG),
        words: &[("off", "none"), ("xhigh", "high")],
        ..KnobDecl::new(
            Knob::Reasoning,
            "effort",
            &["--reasoning-effort"],
            ValueRule::OneOf(&["none", "low", "medium", "high"]),
        )
    },
];

/// Edge0 keeps its own wire id and family: `edge0-infer` is a program of its own in front of the
/// engine, with its own command line and model folders.
pub(super) static EDGE0_SPEC: EngineSpec = EngineSpec {
    kind: BackendKind::Edge0,
    family: EngineFamily::Edge0,
    variant: None,
    label: "Edge0",
    project_url: Some("https://github.com/Edge0-AI/Edge0"),
    caps: EDGE0_CAPABILITIES,
    readiness: ReadinessSpec::Http(HttpReadiness {
        path: "/health",
        ready_marker: "edge0 /health loaded",
        required_json_fields: &[],
        required_json_bool_fields: &[("loaded", true)],
        monitor_after_ready: true,
        restore_idle: None,
        // `--strata-ready-timeout` defaults to 1800 s; the first start of 145B reads about 50 GB.
        timeout: std::time::Duration::from_secs(1_800),
    }),
    artifacts: EDGE0_ARTIFACTS,
    listen: LISTEN_ON_LOOPBACK,
    launch: NO_LAUNCH_HOOKS,
    features: &[],
    knobs: EDGE0_KNOBS,
    reserved: &[],
    rules: &[],
    file_rules: &[],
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

    #[test]
    fn edge0_is_its_own_family_with_its_wire_id() {
        let spec = BackendKind::Edge0.spec();
        assert_eq!(spec.family, EngineFamily::Edge0);
        assert_eq!(spec.variant, None);
        assert_eq!(BackendKind::Edge0.as_str(), "edge0");
        assert_eq!("edge0".parse::<BackendKind>(), Ok(BackendKind::Edge0));
        assert_eq!(
            serde_json::to_string(&BackendKind::Edge0).unwrap(),
            r#""edge0""#
        );
    }

    #[test]
    fn edge0_waits_for_the_loaded_engine_and_keeps_watching_it() {
        let readiness = BackendKind::Edge0.spec().readiness.http().unwrap();
        assert_eq!(readiness.path, "/health");
        assert_eq!(readiness.required_json_bool_fields, &[("loaded", true)]);
        assert!(readiness.monitor_after_ready);
        assert_eq!(readiness.timeout, std::time::Duration::from_secs(1_800));
    }

    #[test]
    fn edge0_reads_strata_metrics_and_declares_no_native_shutdown() {
        let caps = BackendKind::Edge0.capabilities();
        assert_eq!(caps.telemetry, TelemetryStrategy::StrataMetrics);
        assert_eq!(caps.http_shutdown, None);
        assert!(caps.process_group);
        assert!(!caps.weights_in_vram);
        assert_eq!(caps.fit, FitRule::Folder(FIT_EDGE0));
        assert_eq!(caps.artifact_policy, ArtifactPolicy::RequiredDirectory);
        assert_eq!(caps.inspect, Some(&EDGE0_INSPECT));
    }

    fn knob(field: &str) -> &'static KnobDecl {
        EDGE0_KNOBS
            .iter()
            .find(|decl| decl.field == field)
            .unwrap_or_else(|| panic!("no knob `{field}`"))
    }

    /// The memory is the row's `context`, which the adapter writes as `--context`: the knob is
    /// declared so that the page offers it, with the limits `serve` states for the option.
    #[test]
    fn the_memory_is_declared_with_the_limits_serve_states() {
        let memory = knob("ceiling");
        assert_eq!(
            (memory.knob, memory.flags),
            (Knob::Slots, &["--context"][..])
        );
        assert_eq!(memory.row_key, Some(RowKey::Context));
        for accepted in ["1", "8192", "131072", "262144", "999999999"] {
            assert!(memory.value.accepts(accepted, 0), "{accepted}");
        }
        // `--context` is a positive integer of at most nine digits (`serve_delegate_registry.cpp`).
        for refused in ["0", "-1", "1000000000", "auto", "", "128K"] {
            assert!(!memory.value.accepts(refused, 0), "{refused}");
        }
    }

    /// `serve` rejects its own `--thinking` for a delegated model; the level of the thinking is a
    /// word of the engine's command line that `serve` carries as `--strata-arg`, and the page's
    /// highest level is the engine's `high` (it has no `xhigh`).
    #[test]
    fn the_thinking_is_a_level_carried_behind_strata_arg() {
        let effort = knob("effort");
        assert_eq!(effort.knob, Knob::Reasoning);
        assert_eq!(effort.flags, &["--reasoning-effort"]);
        assert_eq!(effort.wrapper, Some(STRATA_ARG));
        assert_eq!(effort.engine_word("off"), "none");
        assert_eq!(effort.engine_word("xhigh"), "high");
        assert_eq!(effort.profile_word("high"), "xhigh");
        for level in ["none", "low", "medium", "high"] {
            assert!(effort.value.accepts(level, 0), "{level}");
        }
        for refused in ["xhigh", "on", "off", ""] {
            assert!(!effort.value.accepts(refused, 0), "{refused}");
        }
    }

    #[test]
    fn edge0_names_its_picture_reader_in_the_launch_template() {
        assert_eq!(
            BackendKind::Edge0.capabilities().vision,
            VisionSwitch::ProjectorInTemplate(&EDGE0_READER)
        );
    }

    #[test]
    fn a_folder_without_its_skeleton_is_refused_with_the_member() {
        let root = crate::testkit::TempDir::new("edge0-artifacts");
        for member in EDGE0_MODEL_FILES {
            root.write(member, b"x");
        }
        let folder = root.path().display().to_string();
        let args = vec!["serve".to_owned(), "--model".to_owned(), folder];
        let caps = BackendKind::Edge0.capabilities();
        assert!(
            caps.artifact_arguments
                .validate(&args, caps.artifact_policy, "edge0-145b")
                .is_ok()
        );
        std::fs::remove_file(root.join("model-skeleton.gguf")).unwrap();
        let error = caps
            .artifact_arguments
            .validate(&args, caps.artifact_policy, "edge0-145b")
            .unwrap_err();
        assert_eq!(error.code(), "member_missing");
        assert!(error.to_string().contains("model-skeleton.gguf"), "{error}");
    }
}
