//! The engine each backend kind runs, as one record. [`EngineSpec`] gathers what a kind declares
//! about itself (its capability table, the artifact arguments it validates, the flags it listens
//! on and the flags the supervisor adds to its launch) behind [`BackendKind::spec`], so a
//! consumer asks one place instead of six.
//!
//! Data only: every value is a `static` next to the capability table of its kind
//! (`capabilities.rs`), and [`BackendKind::capabilities`] reads `spec().caps`. A record's family
//! says which engine a kind belongs to; its variant names a build of that engine (PolyStrata is
//! the `poly` variant of the Strata family, and keeps its own wire id).
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

use super::BackendKind;
use super::artifacts::ArtifactArguments;
use super::capabilities::{self, BackendCapabilities, HttpReadiness};
use super::features::{BuildVerification, Feature, FeatureDecl, FeatureSet, FeatureState};
use super::knobs::{FileRule, KnobDecl, KvEngineRules, KvTypeBytes, Rule};
use std::time::Duration;

/// The engine a kind runs. Several kinds can share one family (Strata and PolyStrata).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EngineFamily {
    LlamaCpp,
    Vllm,
    NInfer,
    FreeToken,
    Strata,
    Edge0,
    /// Basalt's `basalt serve`, a fork of Strata for Blackwell cards, with a Python server of its
    /// own in front of the engine.
    Basalt,
}

impl EngineFamily {
    /// The word `/models` publishes as `engine_family`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::LlamaCpp => "llama-cpp",
            Self::Vllm => "vllm",
            Self::NInfer => "ninfer",
            Self::FreeToken => "freetoken",
            Self::Strata => "strata",
            Self::Edge0 => "edge0",
            Self::Basalt => "basalt",
        }
    }
}

/// Everything one backend kind declares about its engine. Reached through [`BackendKind::spec`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct EngineSpec {
    /// The kind this record belongs to. Its wire and catalog id (`as_str`) are unchanged.
    pub(crate) kind: BackendKind,
    /// The engine this kind runs.
    pub(crate) family: EngineFamily,
    /// A build of the family that differs from its main line: `None` for the main line,
    /// `Some("poly")` for PolyStrata.
    pub(crate) variant: Option<&'static str>,
    /// The engine's name as a person writes it.
    pub(crate) label: &'static str,
    /// The engine's official project page, shown as a link on the Engines screen; `None` until one is confirmed.
    pub(crate) project_url: Option<&'static str>,
    /// What the kind declares about its readiness, shutdown, slots, caches and telemetry; the
    /// table [`BackendKind::capabilities`] returns.
    pub(crate) caps: BackendCapabilities,
    /// How a launch of this engine is known to serve: a health endpoint that is polled, or
    /// markers in its log.
    pub(crate) readiness: ReadinessSpec,
    /// The artifact arguments the engine validates; the same table as
    /// `caps.artifact_arguments`.
    pub(crate) artifacts: ArtifactArguments,
    /// Where the engine's HTTP server listens.
    pub(crate) listen: ListenSpec,
    /// The flags the supervisor adds to a launch.
    pub(crate) launch: LaunchHooks,
    /// The rules that detect the features of an installed build. Empty until a backend step
    /// declares its first.
    pub(crate) features: &'static [FeatureDecl],
    /// The knobs the engine exposes and the flags each is written with. A flag no row lists has
    /// no reading and stays raw. Empty until a backend step declares its first rows.
    pub(crate) knobs: &'static [KnobDecl],
    /// The options the launcher sets itself and refuses in a row, a preset and a request. Empty
    /// until the engine's adapter reads this list instead of its own.
    pub(crate) reserved: &'static [&'static str],
    /// The constraints on what a launch states (R-01 to R-18), as data. Empty for an engine that
    /// declares none.
    pub(crate) rules: &'static [Rule],
    /// The constraints that need a fact of the **model file** (R-02, R-10), as data: what they
    /// read of the launch and of the file. Judged as warnings by `launch::file_rules`, never as a
    /// refusal. Empty for an engine whose rows name no file the rules can read.
    pub(crate) file_rules: &'static [FileRule],
    /// What one KV cache type of the engine costs per element, in the words its options take
    /// (`KvTypeBytes`). `launch::kv_precision` reads the pair a launch states off it. Empty for
    /// an engine whose cache types are not measured here: a launch that states a cache type on it
    /// has a cache the estimate does not name, which is unknown and never a guess.
    pub(crate) kv_types: &'static [KvTypeBytes],
    /// What the engine does to the cache types before it allocates (`KvEngineRules`); `NONE` for
    /// an engine that allocates what the launch states.
    pub(crate) kv_rules: KvEngineRules,
    /// Whether the engine reads `_` in a long option name as `-` (`--cache_type_k` is
    /// `--cache-type-k`): llama.cpp does, for every option. The rows are read that way.
    pub(crate) long_option_underscores: bool,
    /// Whether the engine's argument parser takes a unique prefix of a long option for the option
    /// (`--max-running` is `--max-running-requests`): an `argparse` parser does unless it says
    /// not to. The rows are read that way, so that a raw abbreviation next to a typed token is
    /// seen; a prefix of several options is the engine's error, and is left as written.
    pub(crate) long_option_prefixes: bool,
    /// How an installed build says which variant of its family it is; `None` for an engine whose
    /// kind is the only variant there is.
    pub(crate) variant_rule: Option<VariantRule>,
    /// The versions of the engine's request-log schema the performance session reads. A log of any
    /// other version is refused, so that a changed wire contract is not priced wrongly. Empty for
    /// an engine whose telemetry is not a versioned log.
    pub(crate) telemetry_schemas: &'static [u64],
    /// The versions of this engine that have been tried against Inference Brain. A build whose
    /// probed version is none of them is `Untested`; empty pins nothing.
    pub(crate) qualified_versions: &'static [&'static str],
}

impl EngineSpec {
    /// The variant of a build of this engine whose variant rule found `reading`: the variant it
    /// names, none for the main line, and the variant the spec declares when nothing was read.
    pub(crate) fn variant_for(&self, reading: VariantReading) -> Option<&'static str> {
        match reading {
            VariantReading::Is(variant) => Some(variant),
            VariantReading::MainLine => None,
            VariantReading::Unread => self.variant,
        }
    }

    /// The knob row any of whose spellings is `name`.
    pub(crate) fn row_of(&self, name: &str) -> Option<&'static KnobDecl> {
        self.knobs.iter().find(|row| row.flags.contains(&name))
    }

    /// The rule that detects `feature`, when the spec declares one.
    pub(crate) fn rule(&self, feature: Feature) -> Option<&'static FeatureDecl> {
        self.features.iter().find(|decl| decl.feature == feature)
    }
}

/// How the files of an installed engine say which variant of its family it is: the variant a
/// build has when `feature` is present, and none (the main line) when it is absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VariantRule {
    pub(crate) feature: Feature,
    pub(crate) when_present: &'static str,
}

/// What a variant rule found in an installed engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VariantReading {
    /// The engine is this variant of its family.
    Is(&'static str),
    /// The engine is the main line of its family.
    MainLine,
    /// The rule could not be evaluated, or the spec declares none: nothing is said.
    Unread,
}

impl VariantRule {
    /// The reading for the state the rule's feature was found in.
    pub(crate) fn read(self, state: FeatureState) -> VariantReading {
        match state {
            FeatureState::Present => VariantReading::Is(self.when_present),
            FeatureState::Absent => VariantReading::MainLine,
            FeatureState::Unknown => VariantReading::Unread,
        }
    }
}

/// How the supervisor learns that a launch of an engine serves. Data only: the watchers in
/// `readiness` read it, and no call site names an engine to choose one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadinessSpec {
    /// The engine serves a health endpoint, polled until it answers as declared.
    Http(HttpReadiness),
    /// The engine writes lines to its log when it is up; nothing is polled, and a deadline is
    /// all that is enforced.
    Log(LogMarkers),
}

/// The lines of an engine's log that mark its start-up, and how long it may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LogMarkers {
    /// The engine has loaded its model and is entering its serving loop.
    pub(crate) main_loop: &'static str,
    /// Every slot is idle: the engine can take a request.
    pub(crate) slots_idle: &'static str,
    /// The server socket is open; counts as ready when the engine never prints `slots_idle`.
    pub(crate) listening: &'static [&'static str],
    /// How long the start may take unless the catalog says otherwise.
    pub(crate) timeout: Duration,
}

impl ReadinessSpec {
    /// The HTTP readiness of an engine that declares one.
    pub(crate) const fn http(self) -> Option<HttpReadiness> {
        match self {
            Self::Http(readiness) => Some(readiness),
            Self::Log(_) => None,
        }
    }

    /// How long a start may take unless the catalog says otherwise.
    pub(crate) const fn timeout(self) -> Duration {
        match self {
            Self::Http(readiness) => readiness.timeout,
            Self::Log(markers) => markers.timeout,
        }
    }
}

/// The options that say where the engine's HTTP server listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ListenSpec {
    pub(crate) host_flag: &'static str,
    pub(crate) port_flag: &'static str,
    pub(crate) host: HostPolicy,
}

/// Where the listen address comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostPolicy {
    /// Inference Brain always passes this host.
    Fixed(&'static str),
    /// The launch (the catalog row or a request) sets the host, or the engine's own default
    /// applies.
    FromLaunch,
}

/// The flags the supervisor adds to a launch of this engine, on top of what the backend's
/// command builder produces. `None` where it adds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LaunchHooks {
    pub(crate) slot_cache: Option<SlotCacheFlags>,
    /// The flag that turns on the engine's metrics endpoint.
    pub(crate) metrics_flag: Option<&'static str>,
    pub(crate) request_log: Option<RequestLogFlags>,
}

/// The options of the slot cache (the prompt and conversation cache).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SlotCacheFlags {
    /// Names the directory the engine saves slots to.
    pub(crate) save_path: &'static str,
    /// Names the directory a staged writeback is captured in, for an engine that has one.
    pub(crate) stage_path: Option<&'static str>,
    /// Removed from the launch when the cache directory turns out to be unusable.
    pub(crate) strip_on_failure: &'static [&'static str],
}

/// The options of the engine's request log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RequestLogFlags {
    /// Names the file the engine appends its request records to.
    pub(crate) path_flag: &'static str,
    /// Sets how often the engine writes a throughput record.
    pub(crate) stats_interval_flag: &'static str,
}

/// The build of an engine a launch runs on: its family and variant, what a probe read of it and
/// how far that can be trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EngineBuild {
    pub(crate) family: EngineFamily,
    pub(crate) variant: Option<&'static str>,
    /// `None` when no probe could read a version.
    pub(crate) version: Option<String>,
    pub(crate) features: FeatureSet,
    pub(crate) verification: BuildVerification,
}

impl EngineBuild {
    /// The build a launch assumes when no probe has run: the spec's family and variant, no
    /// version, every declared feature unknown and the whole unverified.
    pub(crate) fn static_for(spec: &EngineSpec) -> Self {
        Self {
            family: spec.family,
            variant: spec.variant,
            version: None,
            features: FeatureSet::unknown(spec.features),
            verification: BuildVerification::Unverified,
        }
    }
}

impl BackendKind {
    /// The record this kind declares about its engine.
    pub(crate) const fn spec(self) -> &'static EngineSpec {
        match self {
            Self::LlamaCpp => &capabilities::LLAMA_CPP_SPEC,
            Self::Vllm => &capabilities::VLLM_SPEC,
            Self::NInfer => &capabilities::NINFER_SPEC,
            Self::FreeToken => &capabilities::FREETOKEN_SPEC,
            Self::Strata => &capabilities::STRATA_SPEC,
            Self::PolyStrata => &capabilities::POLYSTRATA_SPEC,
            Self::Edge0 => &super::edge0::EDGE0_SPEC,
            Self::Basalt => &super::basalt::BASALT_SPEC,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "127.0.0.1";

    #[test]
    fn spec_caps_equal_capabilities_for_every_kind() {
        for kind in BackendKind::ALL {
            assert_eq!(kind.spec().caps, kind.capabilities(), "{}", kind.as_str());
        }
    }

    #[test]
    fn spec_artifacts_are_the_capability_artifact_arguments() {
        for kind in BackendKind::ALL {
            let spec = kind.spec();
            assert_eq!(
                spec.artifacts,
                spec.caps.artifact_arguments,
                "{}",
                kind.as_str()
            );
        }
    }

    #[test]
    fn project_urls_are_https_on_the_known_hosts() {
        for kind in BackendKind::ALL {
            if let Some(url) = kind.spec().project_url {
                assert!(url.starts_with("https://github.com/"), "{}", kind.as_str());
            }
        }
    }

    #[test]
    fn spec_kind_matches_its_registry_position() {
        for (index, kind) in BackendKind::ALL.into_iter().enumerate() {
            assert_eq!(BackendKind::ALL[index].spec().kind, kind);
            assert_eq!(kind.spec().kind, kind);
        }
    }

    #[test]
    fn every_kind_has_its_own_non_empty_label() {
        let labels: Vec<&str> = BackendKind::ALL
            .iter()
            .map(|kind| kind.spec().label)
            .collect();
        for (index, label) in labels.iter().enumerate() {
            assert!(!label.is_empty(), "{}", BackendKind::ALL[index].as_str());
            assert!(
                !labels[..index].contains(label),
                "{label} is declared twice"
            );
        }
    }

    #[test]
    fn launch_hooks_name_exactly_the_flags_the_supervisor_adds_today() {
        let none = LaunchHooks {
            slot_cache: None,
            metrics_flag: None,
            request_log: None,
        };
        let expected = [
            (
                BackendKind::LlamaCpp,
                LaunchHooks {
                    slot_cache: Some(SlotCacheFlags {
                        save_path: "--slot-save-path",
                        stage_path: None,
                        strip_on_failure: &["--slot-save-path", "--expert-profile-save"],
                    }),
                    metrics_flag: Some("--metrics"),
                    request_log: None,
                },
            ),
            (BackendKind::Vllm, none),
            (
                BackendKind::NInfer,
                LaunchHooks {
                    request_log: Some(RequestLogFlags {
                        path_flag: "--request-log-jsonl",
                        stats_interval_flag: "--log-stats-interval-ms",
                    }),
                    ..none
                },
            ),
            (BackendKind::FreeToken, none),
            (
                BackendKind::Strata,
                LaunchHooks {
                    slot_cache: Some(SlotCacheFlags {
                        save_path: "--slot-save-path",
                        stage_path: Some("--slot-save-stage-path"),
                        strip_on_failure: &["--slot-save-path", "--expert-profile-save"],
                    }),
                    ..none
                },
            ),
            (BackendKind::PolyStrata, none),
            (BackendKind::Edge0, none),
            (BackendKind::Basalt, none),
        ];
        assert_eq!(expected.map(|(kind, _)| kind), BackendKind::ALL);
        for (kind, hooks) in expected {
            assert_eq!(kind.spec().launch, hooks, "{}", kind.as_str());
        }
        // `supervisor/start.rs` strips one list for either backend after a cache failure.
        let strip = |kind: BackendKind| kind.spec().launch.slot_cache.map(|c| c.strip_on_failure);
        assert_eq!(strip(BackendKind::LlamaCpp), strip(BackendKind::Strata));
    }

    /// S3 (the telemetry hook) runs after every transform of the plan, in an order that only
    /// matters to an engine that has both: pinned by there being none.
    #[test]
    fn only_ninfer_has_a_request_log_and_it_has_no_other_launch_hook() {
        for kind in BackendKind::ALL {
            let launch = kind.spec().launch;
            assert_eq!(
                launch.request_log.is_some(),
                kind == BackendKind::NInfer,
                "{}",
                kind.as_str()
            );
            if launch.request_log.is_some() {
                assert!(launch.slot_cache.is_none(), "{}", kind.as_str());
                assert!(launch.metrics_flag.is_none(), "{}", kind.as_str());
            }
        }
    }

    #[test]
    fn listen_flags_are_host_and_port_for_all_six() {
        for kind in BackendKind::ALL {
            let listen = kind.spec().listen;
            assert_eq!(listen.host_flag, "--host", "{}", kind.as_str());
            assert_eq!(listen.port_flag, "--port", "{}", kind.as_str());
        }
    }

    #[test]
    fn only_llama_cpp_and_vllm_take_their_host_from_the_launch() {
        for kind in BackendKind::ALL {
            let expected = match kind {
                BackendKind::LlamaCpp | BackendKind::Vllm => HostPolicy::FromLaunch,
                _ => HostPolicy::Fixed(HOST),
            };
            assert_eq!(kind.spec().listen.host, expected, "{}", kind.as_str());
        }
    }

    #[test]
    fn a_static_build_has_the_family_and_variant_of_its_spec_and_nothing_probed() {
        for kind in BackendKind::ALL {
            let spec = kind.spec();
            assert_eq!(
                EngineBuild::static_for(spec),
                EngineBuild {
                    family: spec.family,
                    variant: spec.variant,
                    version: None,
                    features: FeatureSet::unknown(spec.features),
                    verification: BuildVerification::Unverified,
                },
                "{}",
                kind.as_str()
            );
        }
    }

    #[test]
    fn llama_cpp_and_both_strata_kinds_declare_feature_rules_and_only_strata_pins_versions() {
        for kind in BackendKind::ALL {
            let spec = kind.spec();
            let has_rules = matches!(
                kind,
                BackendKind::LlamaCpp | BackendKind::Strata | BackendKind::PolyStrata
            );
            assert_eq!(spec.features.is_empty(), !has_rules, "{}", kind.as_str());
            assert_eq!(
                spec.qualified_versions.is_empty(),
                kind != BackendKind::Strata,
                "{}",
                kind.as_str()
            );
        }
    }

    #[test]
    fn every_engine_declares_knob_rows() {
        for kind in BackendKind::ALL {
            assert!(!kind.spec().knobs.is_empty(), "{}", kind.as_str());
        }
    }

    /// The Strata kinds' adapters read their reserved options from the spec; the other adapters
    /// keep a list of their own.
    #[test]
    fn the_strata_kinds_declare_their_reserved_options_in_the_spec() {
        for kind in BackendKind::ALL {
            let reserved = kind.spec().reserved;
            let strata_kind = matches!(kind, BackendKind::Strata | BackendKind::PolyStrata);
            assert_eq!(reserved.is_empty(), !strata_kind, "{}", kind.as_str());
            let mut sorted = reserved.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), reserved.len(), "{}", kind.as_str());
            assert!(reserved.iter().all(|name| name.starts_with("--")));
        }
        assert_eq!(BackendKind::Strata.spec().reserved.len(), 20);
        assert_eq!(BackendKind::PolyStrata.spec().reserved.len(), 16);
    }

    /// NInfer reads the union of the schemas its engine lines wrote and that were checked; 22, 26
    /// and 28 are left out on purpose. Ascending, so the refusal reads in order.
    #[test]
    fn only_ninfer_reads_a_versioned_request_log() {
        for kind in BackendKind::ALL {
            let schemas = kind.spec().telemetry_schemas;
            if kind == BackendKind::NInfer {
                assert_eq!(schemas, [20, 21, 23, 24, 25, 27, 29, 33]);
            } else {
                assert!(schemas.is_empty(), "{}", kind.as_str());
            }
        }
    }

    #[test]
    fn every_kind_names_its_engine_family() {
        let families = BackendKind::ALL.map(|kind| (kind.spec().family, kind.spec().variant));
        assert_eq!(
            families,
            [
                (EngineFamily::LlamaCpp, None),
                (EngineFamily::Vllm, None),
                (EngineFamily::NInfer, None),
                (EngineFamily::FreeToken, None),
                (EngineFamily::Strata, None),
                (EngineFamily::Strata, Some("poly")),
                (EngineFamily::Edge0, None),
                (EngineFamily::Basalt, None),
            ]
        );
    }

    #[test]
    fn polystrata_is_a_strata_variant_with_the_polystrata_wire_id() {
        let spec = BackendKind::PolyStrata.spec();
        assert_eq!(spec.family, EngineFamily::Strata);
        assert_eq!(spec.variant, Some("poly"));
        assert_eq!(spec.kind.as_str(), "polystrata");
        assert_eq!(
            serde_json::to_string(&spec.kind).unwrap(),
            r#""polystrata""#
        );
        assert_eq!(
            "polystrata".parse::<BackendKind>(),
            Ok(BackendKind::PolyStrata)
        );
    }
}
