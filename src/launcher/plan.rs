//! Resolving a launch plan from a request or from a built command, and checking it: the
//! `impl LaunchPlan` blocks that need the adapters and the catalog, which the plan type in
//! `launch` cannot name. `file_facts` is the one block here that reads a file
//! (`LaunchPlan::judge_model_file`, for the rules that need a fact of the model file), so only a
//! caller that holds no lock calls it.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::{EngineBuild, EngineSpec};
use crate::backends::adapter::{PassedOn, RenderInput, ResolveInput, adapter};
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, ModelConfig};
use crate::launch::knobs::{self, ResolvedKnobs, RowKeys, Sources};
use crate::launch::plan::{LaunchPlan, LaunchRole, Listen, PlanFacts, slot_save_path_of};
use crate::launch::resolve;
use crate::launch::slots::ModelSlots;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use std::sync::Arc;

#[cfg(all(test, unix))]
thread_local! {
    /// How many plans this thread has asked `resolve` for.
    static RESOLVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of times `LaunchPlan::resolve` has run on this thread, for a test that counts the
/// plans a listing builds.
#[cfg(all(test, unix))]
pub(crate) fn resolved_plans() -> usize {
    RESOLVED.with(std::cell::Cell::get)
}

impl LaunchPlan {
    /// The plan for `request`, at `Built`. Renders through the adapter of the model's backend and
    /// reads the facts off the result. Pure: it creates no directory, reads no file and starts no
    /// process, and takes no lock but the `EngineBuilds` leaf one (a lookup in memory), so it is
    /// safe under any lock.
    ///
    /// The error is the adapter's, in the adapter's order; a model that does not resolve fails
    /// first. [`super::build_command`] is this with a `Preview` role and nothing kept but the
    /// built command.
    pub(crate) fn resolve(
        config: &Config,
        builds: &EngineBuilds,
        request: &LaunchRequest,
        role: LaunchRole,
    ) -> Result<Self, LaunchError> {
        #[cfg(all(test, unix))]
        RESOLVED.with(|count| count.set(count.get() + 1));
        let model = config.resolve_model(&request.model)?;
        let kind = model.backend_kind();
        let engine = adapter(kind);
        let build = build_of(config, builds, kind, Some(model), engine.spec());
        let input = ResolveInput {
            config,
            model,
            request,
            build: &build,
        };
        let render = RenderInput::of(input);
        let built = engine.render(&render)?;
        let passed = engine.passed_on(&input);
        let knobs = knobs_of(engine.spec(), &input, passed, (&built, render.context()))?;
        let facts = facts_of(engine.spec(), Some(model.context), &built);
        Ok(Self::at_built(engine.spec(), build, role, built, facts).with_knobs(knobs))
    }

    /// The plan of a command that was built earlier, at `Built`: how a restart (a lease that
    /// ends, a probe that restores the model, a wake from hibernation) and every first start
    /// enter the decoration. The command is not rendered again, so a catalog edited meanwhile
    /// changes the build and the facts but not the arguments. Pure like [`Self::resolve`].
    ///
    /// `built` must be an adapter's output, as [`Self::built`] returns it; the command of a plan
    /// that was decorated is not one, and decorating it again would stack what the first
    /// decoration added. Nothing hands this a decorated command: the start and its restarts pass
    /// the stored built command, and the stages after the decoration (the physical stage, the
    /// shutdown check) work on the launched plan and do not rebuild one.
    pub(crate) fn from_built(
        config: &Config,
        builds: &EngineBuilds,
        built: LaunchCommand,
        role: LaunchRole,
    ) -> Self {
        let spec = built.backend.spec();
        let model = config.model(&built.model_key);
        let build = build_of(config, builds, built.backend, model, spec);
        let facts = facts_of(spec, model.map(|model| model.context), &built);
        Self::at_built(spec, build, role, built, facts)
    }

    /// Whether the launch can start: the program is an executable file and the artifacts the
    /// arguments name exist. Stat-level I/O, as [`super::validate_launch`], whose errors it
    /// returns.
    pub(crate) fn check(&self, config: &Config) -> Result<(), LaunchError> {
        super::validate_launch(config, self.command())
    }
}

/// The build `spec`'s engine runs on in `model`'s runtime. A model with no runtime (or no model
/// at all) runs on the static build: a missing runtime is the adapter's to report, in its own
/// order among the checks.
fn build_of(
    config: &Config,
    builds: &EngineBuilds,
    kind: BackendKind,
    model: Option<&ModelConfig>,
    spec: &'static EngineSpec,
) -> Arc<EngineBuild> {
    model
        .and_then(|model| config.backend_runtime(model).ok())
        .map_or_else(
            || Arc::new(EngineBuild::static_for(spec)),
            |runtime| builds.build_for(kind, runtime),
        )
}

/// The facts of `built`: the slots its arguments state against the row's `context`, whether it
/// offloads weights, where it is published, which model it names, where it saves slots,
/// whether it runs one, what its arguments say about the knobs and which credentials its
/// environment names. A row that is not in the catalog has no context to divide, so no slot
/// window.
fn facts_of(spec: &EngineSpec, context: Option<u32>, built: &LaunchCommand) -> PlanFacts {
    // A typed per-request budget follows Basalt's effective parallel setting, including options
    // from the preset or request; the emitted total can differ from the catalog row.
    let context = match spec.caps.slot_context {
        crate::backend_kind::capabilities::SlotContext::SplitOrReplicated { .. } => context
            .and_then(|_| {
                crate::launch::argv::last_stated_value(&built.args, "--max-context")
                    .and_then(|value| value.parse().ok())
            }),
        _ => context,
    };
    let slots = crate::model_slots::derive(built.backend, context.unwrap_or(0), &built.args);
    let knob_values = knobs::values_of(spec, &built.args);
    let shape = crate::model_slots::shape(built.backend, &built.args, slots, &knob_values);
    PlanFacts {
        muse: crate::backends::strata_glimmer::launched(&built.args),
        slots: ModelSlots {
            slot_context: context.and(slots.slot_context),
            ..slots
        },
        shape,
        window: crate::model_slots::window(
            built.backend,
            context.unwrap_or(0),
            &built.args,
            slots,
            shape,
        ),
        offloads_weights: crate::model_profile::offloads_weights(built.backend, &built.args),
        listen: Listen {
            public_host: public_host(&built.args, spec.listen.host_flag),
            public_port: built.port,
        },
        // An option without a value is the artifact check's to refuse, in its own words.
        model_artifact: spec
            .artifacts
            .model_artifact(&built.args)
            .ok()
            .flatten()
            .map(str::to_owned),
        slot_save_path: slot_save_path_of(spec, &built.args),
        single_slot: spec
            .caps
            .parallel_slots
            .is_some_and(|capability| crate::model_slots::is_single_slot(&built.args, capability)),
        knobs: knob_values,
        credentials: built
            .env
            .iter()
            .filter_map(|(_, value)| crate::credentials::marker_name(value))
            .map(str::to_owned)
            .collect(),
    }
}

/// The host the last `host_flag` of `args` names, split or inline, `127.0.0.1` when there is
/// none. A trailing flag with no value names nothing.
fn public_host(args: &[String], host_flag: &str) -> String {
    let inline = format!("{host_flag}=");
    let mut host = "127.0.0.1".to_string();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == host_flag {
            if let Some(value) = args.next() {
                host = value.clone();
            }
        } else if let Some(value) = arg.strip_prefix(&inline) {
            host = value.into();
        }
    }
    host
}

/// The knob readings of `built` with their sources: what the row's typed knobs and keys and
/// raw arguments, the preset's and the request's say as far as the adapter passes them on,
/// settled against the command the adapter made of them, with the notes the adapter has for what
/// it left out, the readings that need a feature the launch's build was not seen to have and the
/// rules of the engine the readings break. A rule that only typed knobs break refuses the
/// launch (`resolve::judge`). The row's `mmproj` is read as the path the command names, under
/// `model_dir`.
fn knobs_of(
    spec: &EngineSpec,
    input: &ResolveInput<'_>,
    passed: PassedOn,
    (built, context): (&LaunchCommand, u32),
) -> Result<ResolvedKnobs, LaunchError> {
    let mmproj = input
        .model
        .mmproj_path(&input.config.settings.model_dir)
        .map(|path| path.display().to_string());
    let sources = Sources {
        typed_row: &passed.typed_row,
        row_args: passed.row.as_deref().unwrap_or(&input.model.args),
        row_keys: RowKeys {
            context: Some(input.model.context),
            mmproj: mmproj.as_deref(),
        },
        preset: passed.preset.as_deref().unwrap_or_else(|| input.preset()),
        request: passed
            .request
            .as_deref()
            .unwrap_or(&input.request.extra_args),
    };
    let mut settled = knobs::of_built(spec, &sources, &built.args);
    settled.precedence = passed.notes;
    settled
        .precedence
        .extend(knobs::abbreviation_notes(spec, &sources));
    settled.unverified = knobs::unverified_of(spec, input.build, &settled.readings);
    settled.findings = resolve::judge(spec, &settled.readings, &built.args, context)
        .map_err(|broken| resolve::rule_refusal(spec, &input.model.key, broken))?;
    Ok(settled)
}

#[cfg(test)]
mod admission_tests;
pub(crate) mod file_facts;
#[cfg(test)]
mod file_facts_tests;
#[cfg(test)]
mod tests;
