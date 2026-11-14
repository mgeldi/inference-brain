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
//! - **Placement.** The engine's placement options (`--vram-reserve-mib`, `--pool-workers`,
//!   `--kv-resident`) travel inside `--strata-arg`, one word each, and the expert cache is the
//!   template's `auto`, so the fit reads no flag and says `unknown` ([`FitRule::Unread`]); the
//!   memory floor of the one-button pair stands in for it.
//!
//! A leaf of the catalog, like the rest of `backend_kind`.

use super::BackendKind;
use super::artifacts::{ArtifactArguments, ArtifactOption};
use super::capabilities::{
    ArtifactPolicy, BackendCapabilities, HttpReadiness, LISTEN_ON_LOOPBACK, NO_LAUNCH_HOOKS,
    SlotContext,
};
use super::engine::{EngineFamily, EngineSpec, ReadinessSpec};
use super::fit_rules::FitRule;
use super::knobs::{Knob, KnobDecl, KvEngineRules, ValueRule};
use super::profile::{EngineProfile, GpuNeed, GpuVendor, ModelFormat, ThroughputFocus};
use super::telemetry::TelemetryStrategy;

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
    fit: FitRule::Unread,
    telemetry: TelemetryStrategy::StrataMetrics,
    request_fields: &[],
    profile: EDGE0_PROFILE,
    kernel_jit: None,
    inspect: Some(&EDGE0_INSPECT),
};

/// The one option of `serve` that is a knob: the card (`cuda` or `cuda:<n>`, the default `cuda:0`).
/// The engine's own placement options are words of `--strata-arg` and read as no knob (see the
/// module header), and `--model-option` repeats with a key in its value (`du=q8`, `ple-io=direct`),
/// which a knob row, whose last occurrence counts, cannot read.
const EDGE0_KNOBS: &[KnobDecl] = &[KnobDecl::new(
    Knob::Placement,
    "device",
    &["--device"],
    ValueRule::NonEmpty,
)];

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
        assert_eq!(caps.fit, FitRule::Unread);
        assert_eq!(caps.artifact_policy, ArtifactPolicy::RequiredDirectory);
        assert_eq!(caps.inspect, Some(&EDGE0_INSPECT));
    }

    #[test]
    fn a_folder_without_its_skeleton_is_refused_with_the_member() {
        let root = crate::testkit::TempDir::new("edge0-artifacts");
        for member in EDGE0_MODEL_FILES {
            root.write(member, b"x");
        }
        let folder = root.path().display().to_string();
        let args = vec!["serve".to_owned(), "--model".to_owned(), folder.clone()];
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
