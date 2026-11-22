//! The adapter registry: one [`EngineAdapter`] per backend kind, reached by [`adapter`]. An
//! adapter pairs the kind's [`EngineSpec`] (its data) with the function that turns a launch
//! request and the row's typed profile into a command ([`EngineAdapter::render`]), so a caller
//! asks the registry instead of matching on the kind.
//!
//! Each adapter is a type of its own, which also says what it passes on of a launch's sources,
//! gives its telemetry hook to the launch or fills in a host setting. The input carries the
//! engine build the launch runs on: what the daemon's last probe read of the runtime, or the
//! static build (nothing probed) for a command that probes nothing or a runtime not read yet.
//!
//! An adapter also owns what its engine's telemetry needs of a launch that is about to be
//! spawned ([`EngineAdapter::prepare_telemetry`]). Most engines need nothing: their session polls
//! an endpoint the engine serves anyway. NInfer's reads a request log the launch has to name.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::{EngineBuild, EngineSpec};
use crate::config::{Config, ModelConfig, Profile};
use crate::launch::follow::follow_memory;
use crate::launch::knobs::PrecedenceNote;
use crate::launch::plan::LaunchPlan;
use crate::launch::resolve::{TypedRow, typed_row_under};
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::performance::{PerformanceError, PreparedPerformanceSession, UNSUPPORTED_SOURCE};
use crate::runtime_modes::overlay::effective_profile;
use std::borrow::Cow;
use std::path::Path;
use std::sync::LazyLock;

use super::basalt::BasaltAdapter;
use super::edge0::Edge0Adapter;
use super::freetoken::FreeTokenAdapter;
use super::llama_cpp::LlamaCppAdapter;
use super::ninfer::NInferAdapter;
use super::polystrata::PolyStrataAdapter;
use super::program::ProgramSpec;
use super::strata::StrataAdapter;
use super::vllm::VllmAdapter;

/// What an adapter reads to build a launch command.
#[derive(Clone, Copy)]
pub(crate) struct ResolveInput<'a> {
    /// The catalog the request resolves in: settings, presets and backend runtimes.
    pub(crate) config: &'a Config,
    /// The catalog row the request resolved to, whose backend kind picked the adapter.
    pub(crate) model: &'a ModelConfig,
    /// The model, preset, port and extra arguments asked for.
    pub(crate) request: &'a LaunchRequest,
    /// The engine build the launch runs on: what the probe read of the runtime, or the static
    /// one (the spec's family and variant, nothing probed) when it has read none. The plan reads
    /// the features the readings of the launch need from it.
    pub(crate) build: &'a EngineBuild,
}

/// The row a launch renders: its typed profile and the raw arguments the profile does not state,
/// beside what every launch reads. The two are the catalog row's own (`RenderInput::of`), or an
/// edited row's (the profile and the arguments `launch::lift::lift` leaves), which is how a
/// lifted row is rendered before anything is written. The row of `resolve` is still the source of
/// everything but the profile and the arguments, so an adapter reads those two from here and
/// never from `resolve.model`; to show an edit, build the edited `ModelConfig`
/// (`LiftResult::edited_row`) and render that with `RenderInput::of`.
pub(crate) struct RenderInput<'a> {
    pub(crate) profile: &'a Profile,
    /// The row's arguments that no typed knob states: the tail, in the row's order.
    pub(crate) raw: &'a [String],
    pub(crate) resolve: ResolveInput<'a>,
}

/// The profile of a row that has none.
static NO_PROFILE: LazyLock<Profile> = LazyLock::new(Profile::default);

impl<'a> RenderInput<'a> {
    /// The catalog row of `resolve` as it stands: its profile (none is an empty one) and all of
    /// its arguments.
    pub(crate) fn of(resolve: ResolveInput<'a>) -> Self {
        Self {
            profile: resolve.model.profile.as_ref().unwrap_or(&NO_PROFILE),
            raw: &resolve.model.args,
            resolve,
        }
    }
}

impl RenderInput<'_> {
    /// The row to render: the catalog's own when the profile and the arguments are its, else a
    /// copy of it that has the profile, the arguments and the context of the edited row. An
    /// adapter that reads the model through this reads the one row it renders.
    pub(crate) fn row(&self) -> Cow<'_, ModelConfig> {
        let model = self.resolve.model;
        let own = self.raw == model.args.as_slice()
            && model.profile.as_ref().unwrap_or(&NO_PROFILE) == self.profile
            && self.context() == model.context;
        if own {
            return Cow::Borrowed(model);
        }
        Cow::Owned(ModelConfig {
            args: self.raw.to_vec(),
            profile: Some(self.profile.clone()),
            context: self.context(),
            ..model.clone()
        })
    }

    /// The row to render and the arguments its typed knobs come to in the engine `spec`; the
    /// prelude of every adapter that renders the profile.
    pub(crate) fn typed(
        &self,
        spec: &EngineSpec,
    ) -> Result<(Cow<'_, ModelConfig>, TypedRow), LaunchError> {
        let row = self.row();
        let typed = self.typed_knobs(spec)?;
        Ok((row, typed))
    }

    /// The arguments the typed knobs of the profile come to in the engine `spec`, once its
    /// `sampling.preset` is expanded (`effective_profile`) and the knobs the request states
    /// through a carrier are left out (`typed_row_under`): the one way an adapter reads the
    /// profile, so that every engine sees a preset as the fields it names and a runtime mode
    /// beats the row.
    pub(crate) fn typed_knobs(&self, spec: &EngineSpec) -> Result<TypedRow, LaunchError> {
        let model = &self.resolve.model.key;
        let own = self.resolve.model.runtime_mode_profile.as_ref();
        let profile = effective_profile(spec, model, self.profile, own)?;
        // The figures bounded by the memory follow it (`launch::follow`), at the memory of this row.
        let (profile, _) = follow_memory(spec, &profile, self.context());
        let request = &self.resolve.request.extra_args;
        typed_row_under(spec, model, &profile, self.raw, request)
    }

    /// The context the row states: the per-slot context times the slots of a typed row, else the
    /// catalog's `context`. They are the same number for a row the catalog loaded; they differ for
    /// a row that was edited and not written yet, which is what the diff of an edit shows.
    pub(crate) fn context(&self) -> u32 {
        let model = self.resolve.model;
        self.profile
            .v1_context(model.backend_kind(), self.raw)
            .unwrap_or(model.context)
    }
}

/// What an adapter that renders the typed profile passes on of it: the arguments of the typed
/// knobs as a source of their own (`Row`), below the row's raw ones, and the notes for the raw
/// arguments that state a typed field too.
pub(crate) fn typed_passed_on(spec: &EngineSpec, input: &ResolveInput<'_>) -> PassedOn {
    let render = RenderInput::of(*input);
    // A row whose typed knobs the engine refuses never gets here: `render` fails first.
    let typed = render.typed_knobs(spec).unwrap_or_default();
    PassedOn {
        typed_row: typed.args,
        notes: typed.notes,
        ..PassedOn::default()
    }
}

/// What the host of the launch offers a telemetry hook: the directory the daemon keeps its logs
/// in, `None` when it keeps none.
pub(crate) struct SpawnHost<'a> {
    pub(crate) log_dir: Option<&'a Path>,
}

/// What a telemetry preparation made and holds until the spawn, which re-checks it right before
/// ([`TelemetryPrep::ready_for_spawn`]). NInfer's request log is the one there is today, see
/// `ninfer/telemetry.rs`.
pub(crate) trait SpawnGuard: std::fmt::Debug + Send {
    /// The telemetry source the session names when the check fails.
    fn source(&self) -> &'static str;

    /// Why what was prepared is no longer what the launch names, `Ok` while it still is.
    fn revalidate(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}

/// What preparing the telemetry of a launch produced: the performance session the launch will
/// bind once it runs, a warning to record once it is installed, and what has to stay alive until
/// then.
#[derive(Debug)]
pub(crate) struct TelemetryPrep {
    pub(crate) session: PreparedPerformanceSession,
    /// Why the telemetry could not be set up, recorded once the launch is installed.
    pub(crate) warning: Option<PerformanceError>,
    /// What the launch names that the spawn re-checks; `None` when it names nothing.
    pub(crate) guard: Option<Box<dyn SpawnGuard>>,
    /// The options the preparation added to the launch, which the spawn takes out again when the
    /// guard fails: they have no use without what it guarded. Options the launch carried
    /// before are not among them.
    pub(crate) added_options: Vec<&'static str>,
}

impl TelemetryPrep {
    /// Nothing to add to the launch and nothing to warn of: only the session is named.
    pub(crate) fn session_only(session: PreparedPerformanceSession) -> Self {
        Self {
            session,
            warning: None,
            guard: None,
            added_options: Vec::new(),
        }
    }

    /// The preparation of an engine whose telemetry needs nothing of the launch: a session that
    /// polls the endpoint its strategy names, or, for an engine with no qualified telemetry, an
    /// unavailable one that says so, with no warning, since nothing was expected of it.
    pub(crate) fn polled(spec: &EngineSpec) -> Self {
        PreparedPerformanceSession::polled(spec.caps.telemetry).map_or_else(
            || {
                Self::unavailable_unwarned(
                    UNSUPPORTED_SOURCE,
                    PerformanceError::UnsupportedBackend {
                        backend: spec.kind.as_str(),
                    },
                )
            },
            Self::session_only,
        )
    }

    /// The telemetry of `source` could not be set up: the session is unavailable and the error is
    /// the warning recorded once the launch is installed.
    pub(crate) fn unavailable(source: &'static str, error: PerformanceError) -> Self {
        Self {
            warning: Some(error.clone()),
            ..Self::unavailable_unwarned(source, error)
        }
    }

    fn unavailable_unwarned(source: &'static str, error: PerformanceError) -> Self {
        Self::session_only(PreparedPerformanceSession::unavailable(source, error))
    }

    /// Re-checks what the launch names right before the spawn. When it is no longer what was
    /// prepared, the options this preparation added are taken out of the launch again and the
    /// session becomes unavailable, with the failure as its warning.
    pub(crate) fn ready_for_spawn(&mut self, plan: &mut LaunchPlan) {
        let Some(guard) = self.guard.as_ref() else {
            return;
        };
        let Err(failure) = guard.revalidate() else {
            return;
        };
        let source = guard.source();
        for option in std::mem::take(&mut self.added_options) {
            plan.remove_option(option);
        }
        *self = Self::unavailable(source, PerformanceError::SetupFailed(failure.to_string()));
    }
}

impl ResolveInput<'_> {
    /// The arguments of the preset the request names; none for a name the catalog does not have,
    /// which an adapter has refused before anything asks.
    pub(crate) fn preset(&self) -> &[String] {
        self.config
            .presets
            .get(&self.request.preset)
            .map_or(&[][..], Vec::as_slice)
    }
}

/// What an adapter passes on of the sources of a launch, which the command it builds does not
/// show, and what it has to say about the rest. A source that is `None` is passed on whole, as
/// the catalog and the request wrote it; `Some` holds the arguments of that source as the adapter
/// passes them on, spelled the way the engine reads them. The knob readings take the sources
/// this way, so a token the adapter drops is never credited for a value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PassedOn {
    /// The arguments the row's typed profile renders into, as the adapter passes them on; empty
    /// for a row that types none.
    pub(crate) typed_row: Vec<String>,
    pub(crate) row: Option<Vec<String>>,
    pub(crate) preset: Option<Vec<String>>,
    pub(crate) request: Option<Vec<String>>,
    /// What the adapter left out or did not use, for the user to read.
    pub(crate) notes: Vec<PrecedenceNote>,
}

/// One backend's way of building a launch command.
pub(crate) trait EngineAdapter: Sync {
    /// The data the backend declares about itself.
    fn spec(&self) -> &'static EngineSpec;

    /// Where the engine's server program is to be found in a folder a person picked, and how it
    /// names its version (`product::locate_runtime` reads it).
    fn program(&self) -> &'static ProgramSpec;

    /// The command that launches the model of `input`: the adapter's own options, the row's typed
    /// knobs in the order the spec declares them, the row's raw arguments, the preset's and the
    /// request's. A row without a profile renders its arguments as it always did. Pure: it reads
    /// the catalog and the request and creates nothing.
    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError>;

    /// Prepares what the engine's telemetry needs of the launch of `plan`, which is decorated and
    /// about to be spawned: it may change the plan's command (and says what it changed) and
    /// creates what the launch names. It runs under the Supervisor lifecycle lock, on every
    /// target. The default adds nothing ([`TelemetryPrep::polled`]).
    fn prepare_telemetry(&self, _plan: &mut LaunchPlan, _host: &SpawnHost<'_>) -> TelemetryPrep {
        TelemetryPrep::polled(self.spec())
    }

    /// What the adapter passes on of the row's, the preset's and the request's arguments. Pure,
    /// like [`Self::render`], and about the same input; the default passes them all on whole and
    /// has nothing to say.
    fn passed_on(&self, _input: &ResolveInput<'_>) -> PassedOn {
        PassedOn::default()
    }
}

static LLAMA_CPP: LlamaCppAdapter = LlamaCppAdapter;

static VLLM: VllmAdapter = VllmAdapter;

static NINFER: NInferAdapter = NInferAdapter;

static FREETOKEN: FreeTokenAdapter = FreeTokenAdapter;

static STRATA: StrataAdapter = StrataAdapter;

static POLYSTRATA: PolyStrataAdapter = PolyStrataAdapter;

static EDGE0: Edge0Adapter = Edge0Adapter;

static BASALT: BasaltAdapter = BasaltAdapter;

/// The adapter of `kind`.
pub(crate) fn adapter(kind: BackendKind) -> &'static dyn EngineAdapter {
    match kind {
        BackendKind::LlamaCpp => &LLAMA_CPP,
        BackendKind::Vllm => &VLLM,
        BackendKind::NInfer => &NINFER,
        BackendKind::FreeToken => &FREETOKEN,
        BackendKind::Strata => &STRATA,
        BackendKind::PolyStrata => &POLYSTRATA,
        BackendKind::Edge0 => &EDGE0,
        BackendKind::Basalt => &BASALT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_one_adapter_whose_spec_is_its_own() {
        for kind in BackendKind::ALL {
            let spec = adapter(kind).spec();
            assert!(std::ptr::eq(spec, kind.spec()), "{}", kind.as_str());
            assert_eq!(spec.kind, kind);
        }
    }

    fn plan_of(kind: BackendKind) -> LaunchPlan {
        use crate::backends::builds::EngineBuilds;
        use crate::launch::plan::LaunchRole;
        let config =
            crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        let command = LaunchCommand {
            program: "/opt/engine/server".into(),
            args: vec!["--port".into(), "8081".into()],
            env: vec![],
            model_key: "gone".into(),
            port: crate::units::Port::from(8081),
            backend: kind,
            backend_label: "test".into(),
        };
        LaunchPlan::from_built(
            &config,
            &EngineBuilds::static_only(),
            command,
            LaunchRole::Primary,
        )
    }

    /// An engine whose telemetry needs nothing of the launch leaves the plan as it is and says
    /// nothing; only NInfer's hook acts, and without a log directory it warns.
    #[test]
    fn only_ninfer_has_a_telemetry_hook_and_the_rest_poll_what_their_strategy_names() {
        let host = SpawnHost { log_dir: None };
        for kind in BackendKind::ALL {
            let mut plan = plan_of(kind);
            let before = plan.clone();

            let prep = adapter(kind).prepare_telemetry(&mut plan, &host);

            assert_eq!(plan.command(), before.command(), "{}", kind.as_str());
            assert!(plan.edits().is_empty() || kind == BackendKind::NInfer);
            assert!(prep.guard.is_none() && prep.added_options.is_empty());
            let unavailable = prep.warning.is_some();
            assert_eq!(
                unavailable,
                kind == BackendKind::NInfer,
                "{}: only NInfer's log directory can be missing",
                kind.as_str()
            );
        }
    }

    /// The default for an engine with no qualified telemetry names the backend and warns of
    /// nothing: nothing was expected of it.
    #[test]
    fn an_engine_without_telemetry_gets_an_unavailable_session_and_no_warning() {
        let prep = TelemetryPrep::polled(BackendKind::Vllm.spec());
        assert!(prep.warning.is_none());
        let session = prep
            .session
            .bind(crate::performance::PerformanceSessionIdentity {
                model: "m".into(),
                pid: crate::units::Pid::from(1),
                port: crate::units::Port::from(1),
                lifecycle_generation: crate::units::Generation::from(1),
                started_at: std::time::Instant::now(),
            });
        assert_eq!(
            session.unavailable_error().map(PerformanceError::code),
            Some("telemetry_unsupported_backend")
        );
        let llama = TelemetryPrep::polled(BackendKind::LlamaCpp.spec());
        assert!(llama.warning.is_none());
    }
}
