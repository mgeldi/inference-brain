//! Why a launch command could not be built or validated. The `Display` text of each variant is
//! the message the adapters and the launcher produced before the errors were typed;
//! `launch::error::tests::error_text_is_unchanged` pins every variant, and the tables in
//! `backends::tests::errors` pin the refusals of each adapter through `build_command`.
use crate::backend_kind::artifacts::ArtifactError;
use crate::backend_kind::kernel_jit::KernelJit;
use crate::config::ConfigError;
use std::fmt;
use std::path::PathBuf;

/// The largest integer an NInfer server option takes (a C `int`).
pub(crate) const SERVER_INT_MAX: u32 = i32::MAX as u32;

/// Where an option of a launch came from: the three sources the adapters read, lowest priority
/// first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArgSource {
    /// The `args` of the model row in the catalog.
    Model,
    /// The arguments of the preset the request names.
    Preset,
    /// The extra arguments of the request itself.
    Request,
}

impl fmt::Display for ArgSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Model => "model",
            Self::Preset => "preset",
            Self::Request => "request",
        })
    }
}

/// `family` names the backend (`FreeToken`, `NInfer`, `Strata`, `PolyStrata`); `origin` is the
/// source of the offending option.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LaunchError {
    /// The catalog does not resolve the model or its runtime.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A file the launch needs is missing or not usable.
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error("unknown preset: {preset}")]
    UnknownPreset { preset: String },
    #[error("{origin} arguments cannot override reserved {family} option `{option}`")]
    ReservedOption {
        origin: ArgSource,
        family: &'static str,
        option: String,
    },
    #[error(
        "{origin} option `{name}` is not compatible with supervised {family} because `{option}` escapes the Inference Brain process group"
    )]
    ProcessGroupEscape {
        origin: ArgSource,
        family: &'static str,
        name: String,
        option: String,
    },
    #[error("{origin} option `{option}` is not compatible with {family}")]
    LlamaOnlyOption {
        origin: ArgSource,
        family: &'static str,
        option: String,
    },
    #[error("{origin} option `{name}` is not supported by supervised {family}")]
    UnsupportedOption {
        origin: ArgSource,
        family: &'static str,
        name: String,
    },
    /// An option the engine's upstream removed, which the build would refuse as an invalid
    /// argument once it starts: refused before anything is stopped, with what replaces it.
    #[error("{origin} option `{name}` was removed from {family}: use `{instead}` instead")]
    RemovedOption {
        origin: ArgSource,
        family: &'static str,
        name: String,
        instead: &'static str,
    },
    /// A vLLM tool-call parser that needs a token the model folder's tokenizer does not have:
    /// vLLM builds the parser at its start and stops there (`backends::vllm_tools`).
    #[error(
        "{origin} option `--tool-call-parser {parser}` needs the token `{token}`, which this model's tokenizer does not have; vLLM would stop at its start"
    )]
    ToolParserToken {
        origin: ArgSource,
        parser: String,
        token: &'static str,
    },
    /// A start argument that sets a field the engine reads on the request (R-13). The value is the
    /// client's to send with each request; a launch that fixes it answers every request with one
    /// client's number, so the adapter refuses it in the row, the preset and the request.
    #[error(
        "{origin} option `{name}` sets the request field `{field}`, which {family} reads on the request"
    )]
    RequestFieldArgument {
        origin: ArgSource,
        family: &'static str,
        name: String,
        field: &'static str,
    },
    #[error("{origin} {family} option `{name}` requires a value")]
    OptionNeedsValue {
        origin: ArgSource,
        family: &'static str,
        name: String,
    },
    #[error("invalid {family} option `{name}` value `{value}`")]
    InvalidOptionValue {
        family: &'static str,
        name: String,
        value: String,
    },
    #[error("{family} requires `{name}`")]
    MissingPolicyValue {
        family: &'static str,
        name: &'static str,
    },
    #[error("{family} model `{model}` requires a non-empty alias")]
    MissingAlias { family: &'static str, model: String },
    #[error("{family} model `{model}` requires a non-empty served_model_id when configured")]
    EmptyServedModelId { family: &'static str, model: String },
    #[error("{family} model `{model}` requires a non-empty served_model_id or alias")]
    MissingServedModelId { family: &'static str, model: String },
    #[error("{family} option `--port` must be in 1..=65535, got `0`")]
    ZeroListenPort { family: &'static str },
    #[error("{family} port must be in 1..=65535")]
    ZeroPort { family: &'static str },
    #[error("{family} runtime `{runtime}` requires runtime_dir separately from its Python program")]
    MissingRuntimeDir {
        family: &'static str,
        runtime: String,
    },
    #[error("{family} context must be greater than zero")]
    ZeroContext { family: &'static str },
    #[error("Strata Inkling cannot run {}: choose one of the released Inkling 2 Mini files", .path.display())]
    StrataInklingFile { path: PathBuf },
    #[error("Strata Qwen4 GGUF requires the first of two shards and an absolute prepared folder")]
    StrataQwen4Layout,
    /// A pack the Qwen4 route reached that is none of the released tiers: neither its name nor its
    /// header names one, so no conversion exists for it.
    #[error("Strata Qwen4 pack {} is not one of the released Compact, Balanced or Ultra files", .pack.display())]
    StrataQwen4Tier { pack: PathBuf },
    /// A tier whose one-time conversion for the main engine is not on the disk. The engine no
    /// longer reads a `.strata` tier itself, so the start would end in the engine's own argument
    /// error: refused before anything is stopped, with the way out.
    #[error(
        "Strata Qwen4 pack {} has not been converted for the Strata engine yet ({} is not there): run the model's setup again, or add the pack file again, so Inference Brain converts it",
        .pack.display(),
        .dir.display()
    )]
    StrataQwen4NotConverted { pack: PathBuf, dir: PathBuf },
    #[error("Strata options `--ple-file` and `--embd-file` must be given together")]
    PleWithoutEmbedding,
    #[error("Strata option `--ple-shard` cannot be combined with separate PLE and embedding files")]
    PleShardWithSeparateTables,
    #[error(
        "Strata model `{model}`: none of its {shards} shards holds per_layer_token_embd.weight (first shard {})",
        .first.display()
    )]
    PleTableNotFound {
        model: String,
        shards: usize,
        first: PathBuf,
    },
    #[error("{engine} model `{model}` enables vision but has no mmproj")]
    VisionWithoutProjector { engine: &'static str, model: String },
    /// A launch states images and the install it starts has no picture reader program: the engine
    /// would start without one, and a picture would be answered with an error. The words name the
    /// way out (`launcher::reader_template::check`).
    #[error(
        "model `{model}`: this {engine} install has no picture reader program ({}); reinstall {engine} under Engines (\"Reinstall the tested version\"), or switch images off for the model",
        .program.display()
    )]
    ReaderProgramMissing {
        model: String,
        engine: &'static str,
        program: PathBuf,
    },
    /// A launch states images and the row's `mmproj` file is not there.
    #[error(
        "model `{model}`: its picture reader file {} is missing; switch images on again on the model page to fetch it, or switch images off",
        .file.display()
    )]
    ReaderFileMissing { model: String, file: PathBuf },
    /// The launch template of the engine could not be read before a start.
    #[error("model `{model}`: cannot read the engine's launch template {}: {source}", .path.display())]
    ReaderTemplateRead {
        model: String,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The launch template of the engine is not a JSON object.
    #[error("model `{model}`: the engine's launch template {} is not a JSON object: {source}", .path.display())]
    ReaderTemplateParse {
        model: String,
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    /// The launch template of the engine could not be written before a start.
    #[error("model `{model}`: cannot write the engine's launch template {}: {source}", .path.display())]
    ReaderTemplateWrite {
        model: String,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "this Basalt build needs an explicit GPU layout for `--gpu {cards}`. Use one device number, or a list of devices with --gpu-mode peer, split or tensor as supported by the model"
    )]
    BasaltGpuLayout { cards: String },
    #[error(
        "this Basalt build removed `{option}`. Use --gpu, --gpu-mode and --gpu-share to configure multiple devices"
    )]
    BasaltRetiredGpuOption { option: &'static str },
    #[error(
        "this upstream NInfer build does not support the fork option `{option}`. Remove the option or select the fork that provides it"
    )]
    NInferForkOption { option: String },
    #[error(
        "this NInfer build does not support `{option}` for automatic KV sizing. Set --memory-headroom explicitly to choose a startup allowance in bytes"
    )]
    NInferHeadroom { option: String },
    #[error("NInfer option `{option}` requires a value")]
    NInferOptionNeedsValue { option: String },
    #[error("NInfer option `{option}` must be in 1..={SERVER_INT_MAX}, got `{value}`")]
    NInferOutOfRange { option: String, value: String },
    #[error(
        "this NInfer build sizes its KV pool in bytes. Replace the {tokens}-token KV pool with auto or set --context-capacity to a byte size such as 8GiB"
    )]
    NInferBytePool { tokens: String },
    #[error("NInfer `--kv-capacity` ({capacity}) must be at least `--max-context` ({context})")]
    NInferKvTooSmall { capacity: u32, context: u32 },
    #[error("model `{model}` backend executable missing or not executable: {}", .program.display())]
    ExecutableMissing { model: String, program: PathBuf },
    /// The engine ships no prebuilt kernel for the model and cannot build one: the tools are
    /// missing, or the row turns the build off (`jit_off`).
    #[error(
        "model `{model}`: this engine version ships no prebuilt kernel for this model ({}), {}",
        .missing.join(", "),
        if *.jit_off {
            format!("and building is switched off by `{}`. Choose a model that is covered, or remove that setting", .need.disable_env)
        } else {
            format!("and the tools to build one are missing. Choose a model that is covered, or install {}", .need.install_hint)
        }
    )]
    KernelsNotCached {
        model: String,
        missing: Vec<String>,
        need: &'static KernelJit,
        jit_off: bool,
        cache: PathBuf,
    },
    /// The engine's own check of the model folder (`edge0-infer inspect`) names required files
    /// the folder lacks for the launch's options.
    #[error(
        "model `{model}`: the model folder is incomplete for this launch; missing: {}",
        .missing.join(", ")
    )]
    ModelIncomplete { model: String, missing: Vec<String> },
    /// A typed knob of the row has no option in the engine, or no spelling the engine reads.
    #[error("model `{model}`: {family} has no option for the typed knob `{field}`")]
    TypedKnobUnsupported {
        model: String,
        family: &'static str,
        field: String,
    },
    /// The `sampling.preset` of a row names no built-in set of sampling defaults. The names
    /// (`<profile>-<mode>`) are not the launch presets of `[presets]`; `known` lists them.
    #[error("model `{model}`: unknown sampling preset `{name}`; the known ones are {known}")]
    UnknownSamplingPreset {
        model: String,
        name: String,
        known: String,
    },
    /// A sampling preset states a value the engine has no option for, and not the neutral one
    /// that could be left out: refused as the same field written by the row would be.
    #[error(
        "model `{model}`: sampling preset `{preset}` states `sampling.{field}` = {value}, which {family} has no option for"
    )]
    SamplingPresetUnrenderable {
        model: String,
        family: &'static str,
        preset: String,
        field: &'static str,
        value: String,
    },
    /// A typed knob breaks a rule of the engine (R-01 to R-18); the same rule on a raw argument
    /// is only a finding.
    #[error("model `{model}`: typed knobs break {family} rule {rule}: {why} ({detail})")]
    TypedRuleViolated {
        model: String,
        family: &'static str,
        rule: &'static str,
        why: &'static str,
        detail: String,
    },
    /// A typed knob states a value outside the domain of the option that writes it.
    #[error(
        "model `{model}`: {family} does not accept `{value}` for the typed knob `{field}`: it takes {accepted}"
    )]
    TypedValueRefused {
        model: String,
        family: &'static str,
        field: String,
        value: String,
        accepted: String,
    },
    /// A typed knob and a raw argument of the row state one setting in a way the engine cannot
    /// have both of (a projector switched off in the profile and a projector in `args`).
    #[error(
        "model `{model}`: the typed knob `{field}` contradicts the raw option `{option}` in `args`"
    )]
    TypedConflictsWithRaw {
        model: String,
        field: String,
        option: String,
    },
}

impl LaunchError {
    /// The reason as one stable word (PL1): a front end that words its own page maps
    /// `executable_missing`, `model_file_missing`, `artifact_missing`, `artifact_not_executable`,
    /// `no_model_artifact`, `kernels_not_cached`, `kernels_jit_off`, `member_missing` and `config`, and shows its lead with the sentence for
    /// `other`. The words stay the launch's own; a code says only which kind of reason it is, and
    /// there is one code per kind.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "config",
            Self::Artifact(error) => error.code(),
            Self::ExecutableMissing { .. } => "executable_missing",
            Self::KernelsNotCached { jit_off: true, .. } => "kernels_jit_off",
            Self::KernelsNotCached { .. } => "kernels_not_cached",
            Self::ModelIncomplete { .. } => "member_missing",
            _ => "other",
        }
    }

    /// The file the sentence names, when it names one: the program that is not there, the artifact
    /// that is missing, the member a tree lacks. A reason that names no file answers `None`.
    pub(crate) fn path(&self) -> Option<String> {
        match self {
            Self::Artifact(error) => error.path(),
            Self::ExecutableMissing { program, .. }
            | Self::ReaderProgramMissing { program, .. } => Some(program.display().to_string()),
            Self::ReaderFileMissing { file, .. } => Some(file.display().to_string()),
            Self::ReaderTemplateRead { path, .. }
            | Self::ReaderTemplateParse { path, .. }
            | Self::ReaderTemplateWrite { path, .. } => Some(path.display().to_string()),
            Self::KernelsNotCached { cache, .. } => Some(cache.display().to_string()),
            Self::ModelIncomplete { missing, .. } => missing.first().cloned(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let text = |value: &str| value.to_owned();
        let cases = [
            (
                LaunchError::Config(ConfigError::UnknownModel {
                    requested: text("x"),
                }),
                "unknown model: x",
            ),
            (
                LaunchError::Artifact(ArtifactError::NoModelArtifact { key: text("m") }),
                "model `m` launch has no model artifact",
            ),
            (
                LaunchError::UnknownPreset { preset: text("p") },
                "unknown preset: p",
            ),
            (
                LaunchError::ReservedOption {
                    origin: ArgSource::Model,
                    family: "NInfer",
                    option: text("--host"),
                },
                "model arguments cannot override reserved NInfer option `--host`",
            ),
            (
                LaunchError::ProcessGroupEscape {
                    origin: ArgSource::Request,
                    family: "FreeToken",
                    name: text("--shell"),
                    option: text("--shell-mode"),
                },
                "request option `--shell` is not compatible with supervised FreeToken because `--shell-mode` escapes the Inference Brain process group",
            ),
            (
                LaunchError::LlamaOnlyOption {
                    origin: ArgSource::Preset,
                    family: "NInfer",
                    option: text("-c"),
                },
                "preset option `-c` is not compatible with NInfer",
            ),
            (
                LaunchError::UnsupportedOption {
                    origin: ArgSource::Preset,
                    family: "Strata",
                    name: text("--bogus"),
                },
                "preset option `--bogus` is not supported by supervised Strata",
            ),
            (
                LaunchError::RemovedOption {
                    origin: ArgSource::Model,
                    family: "llama.cpp",
                    name: text("--no-mmap"),
                    instead: "--load-mode none",
                },
                "model option `--no-mmap` was removed from llama.cpp: use `--load-mode none` instead",
            ),
            (
                LaunchError::ToolParserToken {
                    origin: ArgSource::Request,
                    parser: text("llama3_json"),
                    token: "<|python_tag|>",
                },
                "request option `--tool-call-parser llama3_json` needs the token `<|python_tag|>`, which this model's tokenizer does not have; vLLM would stop at its start",
            ),
            (
                LaunchError::RequestFieldArgument {
                    origin: ArgSource::Model,
                    family: "vLLM",
                    name: text("--thinking-token-budget"),
                    field: "thinking_token_budget",
                },
                "model option `--thinking-token-budget` sets the request field `thinking_token_budget`, which vLLM reads on the request",
            ),
            (
                LaunchError::OptionNeedsValue {
                    origin: ArgSource::Request,
                    family: "Strata",
                    name: text("--spec"),
                },
                "request Strata option `--spec` requires a value",
            ),
            (
                LaunchError::InvalidOptionValue {
                    family: "Strata",
                    name: text("--kv"),
                    value: text("fp16"),
                },
                "invalid Strata option `--kv` value `fp16`",
            ),
            (
                LaunchError::MissingPolicyValue {
                    family: "Strata",
                    name: "--pack",
                },
                "Strata requires `--pack`",
            ),
            (
                LaunchError::MissingAlias {
                    family: "NInfer",
                    model: text("m"),
                },
                "NInfer model `m` requires a non-empty alias",
            ),
            (
                LaunchError::EmptyServedModelId {
                    family: "NInfer",
                    model: text("m"),
                },
                "NInfer model `m` requires a non-empty served_model_id when configured",
            ),
            (
                LaunchError::MissingServedModelId {
                    family: "Strata",
                    model: text("m"),
                },
                "Strata model `m` requires a non-empty served_model_id or alias",
            ),
            (
                LaunchError::ZeroListenPort { family: "NInfer" },
                "NInfer option `--port` must be in 1..=65535, got `0`",
            ),
            (
                LaunchError::ZeroPort { family: "Strata" },
                "Strata port must be in 1..=65535",
            ),
            (
                LaunchError::MissingRuntimeDir {
                    family: "Strata",
                    runtime: text("strata"),
                },
                "Strata runtime `strata` requires runtime_dir separately from its Python program",
            ),
            (
                LaunchError::ZeroContext { family: "Strata" },
                "Strata context must be greater than zero",
            ),
            (
                LaunchError::PleWithoutEmbedding,
                "Strata options `--ple-file` and `--embd-file` must be given together",
            ),
            (
                LaunchError::StrataQwen4Tier {
                    pack: PathBuf::from("/m/renamed.strata"),
                },
                "Strata Qwen4 pack /m/renamed.strata is not one of the released Compact, Balanced or Ultra files",
            ),
            (
                LaunchError::StrataQwen4NotConverted {
                    pack: PathBuf::from("/m/Qwen4-35B-A3B-Compact.strata"),
                    dir: PathBuf::from("/m/main/compact"),
                },
                "Strata Qwen4 pack /m/Qwen4-35B-A3B-Compact.strata has not been converted for the Strata engine yet (/m/main/compact is not there): run the model's setup again, or add the pack file again, so Inference Brain converts it",
            ),
            (
                LaunchError::PleTableNotFound {
                    model: text("m"),
                    shards: 4,
                    first: PathBuf::from("/m-00001-of-00004.gguf"),
                },
                "Strata model `m`: none of its 4 shards holds per_layer_token_embd.weight (first shard /m-00001-of-00004.gguf)",
            ),
            (
                LaunchError::VisionWithoutProjector {
                    engine: "Strata",
                    model: text("m"),
                },
                "Strata model `m` enables vision but has no mmproj",
            ),
            (
                LaunchError::NInferOptionNeedsValue {
                    option: text("--max-context"),
                },
                "NInfer option `--max-context` requires a value",
            ),
            (
                LaunchError::NInferOutOfRange {
                    option: text("--max-context"),
                    value: text("big"),
                },
                "NInfer option `--max-context` must be in 1..=2147483647, got `big`",
            ),
            (
                LaunchError::NInferKvTooSmall {
                    capacity: 100,
                    context: 4096,
                },
                "NInfer `--kv-capacity` (100) must be at least `--max-context` (4096)",
            ),
            (
                LaunchError::ExecutableMissing {
                    model: text("m"),
                    program: PathBuf::from("/bin/ghost"),
                },
                "model `m` backend executable missing or not executable: /bin/ghost",
            ),
            (
                LaunchError::KernelsNotCached {
                    model: text("m"),
                    missing: vec![text("k1"), text("k2")],
                    need: crate::backend_kind::BackendKind::FreeToken
                        .capabilities()
                        .kernel_jit
                        .unwrap(),
                    jit_off: false,
                    cache: PathBuf::from("/c"),
                },
                "model `m`: this engine version ships no prebuilt kernel for this model (k1, k2), and the tools to build one are missing. Choose a model that is covered, or install the CUDA Toolkit 13 with the MSVC build tools and ninja",
            ),
            (
                LaunchError::KernelsNotCached {
                    model: text("m"),
                    missing: vec![text("k1")],
                    need: crate::backend_kind::BackendKind::FreeToken
                        .capabilities()
                        .kernel_jit
                        .unwrap(),
                    jit_off: true,
                    cache: PathBuf::from("/c"),
                },
                "model `m`: this engine version ships no prebuilt kernel for this model (k1), and building is switched off by `FREETOKEN_DISABLE_JIT`. Choose a model that is covered, or remove that setting",
            ),
            (
                LaunchError::TypedKnobUnsupported {
                    model: text("m"),
                    family: "NInfer",
                    field: text("kv.k"),
                },
                "model `m`: NInfer has no option for the typed knob `kv.k`",
            ),
            (
                LaunchError::UnknownSamplingPreset {
                    model: text("m"),
                    name: text("qwen-slow"),
                    known: text("qwen-fast, qwen-coding"),
                },
                "model `m`: unknown sampling preset `qwen-slow`; the known ones are qwen-fast, qwen-coding",
            ),
            (
                LaunchError::SamplingPresetUnrenderable {
                    model: text("m"),
                    family: "Strata",
                    preset: text("qwen-thinking"),
                    field: "presence_penalty",
                    value: text("1.5"),
                },
                "model `m`: sampling preset `qwen-thinking` states `sampling.presence_penalty` = 1.5, which Strata has no option for",
            ),
            (
                LaunchError::TypedRuleViolated {
                    model: text("m"),
                    family: "llama.cpp",
                    rule: "R-01",
                    why: "a quantised V cache needs flash attention",
                    detail: text("kv.v = q8_0; -fa = off"),
                },
                "model `m`: typed knobs break llama.cpp rule R-01: a quantised V cache needs flash attention (kv.v = q8_0; -fa = off)",
            ),
            (
                LaunchError::TypedValueRefused {
                    model: text("m"),
                    family: "NInfer",
                    field: text("sampling.top_k"),
                    value: text("25"),
                    accepted: text("a whole number from 0 to 20"),
                },
                "model `m`: NInfer does not accept `25` for the typed knob `sampling.top_k`: it takes a whole number from 0 to 20",
            ),
            (
                LaunchError::TypedConflictsWithRaw {
                    model: text("m"),
                    field: text("vision.projector"),
                    option: text("--mmproj"),
                },
                "model `m`: the typed knob `vision.projector` contradicts the raw option `--mmproj` in `args`",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn an_argument_source_prints_as_the_word_the_messages_use() {
        assert_eq!(ArgSource::Model.to_string(), "model");
        assert_eq!(ArgSource::Preset.to_string(), "preset");
        assert_eq!(ArgSource::Request.to_string(), "request");
    }

    #[test]
    fn a_wrapped_error_keeps_its_text_and_is_its_own_source() {
        let error = LaunchError::from(ConfigError::EmptyModelKey);

        assert_eq!(error.to_string(), "model key must not be empty");
        assert!(matches!(
            error,
            LaunchError::Config(ConfigError::EmptyModelKey)
        ));
    }
}
