//! The launch plan: one value that carries a launch from the command an adapter rendered to the
//! command that runs. It holds the data of the engine (`EngineSpec`), the build it runs on, what
//! the launch is for (`LaunchRole`), how far it has come (`PlanStage`) and the facts read off the
//! rendered command once (`PlanFacts`).
//!
//! The plan starts at `Built`: the command exactly as the adapter rendered it, which is what
//! `ib dry-run` prints. Resolving one is `launcher::plan` (it renders through the adapter, so it
//! sits above this module), and does no I/O: it creates no directory and reads no file.
//!
//! A `Primary` or `Foreground` plan is then decorated (`launcher::decorate`): the arguments the
//! launch adds to or strips from the built command, which are derived from `built` every time
//! and never from an earlier decoration, so a restart that starts from `built` decorates exactly
//! as the first start did. What each decoration did is kept as [`AppliedEdit`]s.
//!
//! Behind the inference gateway the engine does not listen where the launch is published: the
//! physical stage (`launcher::decorate`) rewrites the listen options of the decorated command to
//! the gateway's private port. The facts do not change with it: [`Listen`] names the public side.
//! The one fact that does follow the command is [`PlanFacts::slot_save_path`].
//!
//! The plan is also where the findings of the rules that need a fact of the model file (R-02,
//! R-10) are kept: [`LaunchPlan::record_file_rule_findings`] judges them from metadata a caller
//! read, because resolving a plan reads no file. The caller that reads it is
//! `LaunchPlan::judge_model_file` in `launcher`, for `ib doctor`, `ib dry-run` and `ib launch`.

use super::LaunchCommand;
use super::argv::{filter_options, has_option, last_stated_value};
use super::knobs::{Finding, KnobValue, PrecedenceNote, ResolvedKnobs};
use super::params::launch_params_json;
use super::slots::{ModelSlots, Pool, SlotPolicy, SlotShape, SlotWindow};
use crate::backend_kind::capabilities::Overload;
use crate::backend_kind::engine::{EngineBuild, EngineSpec};
use crate::backend_kind::knobs::Knob;
use crate::model_file::gguf::GgufFacts;
use crate::units::Port;
use std::path::PathBuf;
use std::sync::Arc;

/// What a launch is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchRole {
    /// Describes a launch and starts nothing: dry-run, health, doctor, listings.
    Preview,
    /// The model the daemon serves.
    Primary,
    /// A model `ib launch` runs in the foreground.
    Foreground,
    /// The approval model that runs next to the primary.
    Sidecar,
    /// A context-size probe at `context` tokens.
    Probe { context: u64 },
}

/// How far a plan has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlanStage {
    /// As the adapter rendered it.
    Built,
    /// With the decorations of its role applied (`LaunchPlan::decorate`).
    Decorated,
    /// With the listen options of the engine rewritten for the gateway's private port
    /// (`LaunchPlan::physical`).
    Physical,
}

/// What a decoration needs to know that only the caller can tell. Each field switches one
/// decoration on; the all-default value decorates with what the plan alone decides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DecorateCtx {
    /// The launch keeps its conversations in this directory: the engine is told to save slots
    /// there unless the command already names a directory (S1).
    pub(crate) conversation_dir: Option<PathBuf>,
    /// The slot-cache directory turned out to be unusable: the options the engine was given for
    /// it are taken out again (S4).
    pub(crate) strip_slot_cache: bool,
    /// The private directory a staged writeback is captured in (S5).
    pub(crate) stage_dir: Option<PathBuf>,
}

/// What a decoration did to one option of the built command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    /// The option was not in the command and is now.
    Added,
    /// The option was in the command and is gone.
    Removed,
    /// The option was in the command and was written again, at the end.
    Replaced,
}

/// One change a decoration made to the built command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppliedEdit {
    pub(crate) kind: EditKind,
    /// The option, as the engine spells it (`--metrics`).
    pub(crate) option: String,
}

/// Where a launch is published, as the built command states it.
///
/// `public_host` is the host option of the built command (`127.0.0.1` when it has none); the
/// physical command's host is the gateway's, so this is always read from `built`. `public_port` is
/// the command's `port`: the request's, else the catalog default, which is what the gateway
/// listens on and what readiness is polled at. It is the port the launch is published on, not a
/// promise about the port an engine binds: without a gateway the engine binds what its arguments
/// say, and for llama.cpp and vLLM a `--port` the catalog row wrote wins over `port`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listen {
    pub(crate) public_host: String,
    pub(crate) public_port: Port,
}

/// What is read off the rendered command once, so that no consumer parses the arguments again.
/// Each task that needs another fact adds it here. Not `Copy`: the facts to come hold lists.
///
/// The facts are those of the built command and stay with every stage, except
/// [`PlanFacts::slot_save_path`], which follows the current command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlanFacts {
    /// The slots the arguments state, with the catalog row's context: what `/models` publishes
    /// for the row. A context option in the preset or the request (`-c`, `--ctx-size`) is not
    /// reflected, so this is not the context the server will run with; a reader that needs that
    /// asks for the effective context, which no fact here states yet.
    pub(crate) slots: ModelSlots,
    /// What the launch runs at once and how it shares its context (`/models`' `effective_slots`
    /// and `slot_policy`): the stated count or the engine's default, from the built command.
    pub(crate) shape: SlotShape,
    /// What one request may use and what the slots share: the figures behind
    /// [`LaunchPlan::admission`].
    pub(crate) window: SlotWindow,
    /// Whether weights are partly placed in system RAM.
    pub(crate) offloads_weights: bool,
    /// Where the launch is published.
    pub(crate) listen: Listen,
    /// The model the arguments name, by the engine's artifact table (`llama.cpp`'s `-m`, NInfer's
    /// first argument, vLLM's `--model` or second argument). `None` when they name none.
    pub(crate) model_artifact: Option<String>,
    /// The launch starts Strata's Muse engine.
    pub(crate) muse: bool,
    /// The value of the last slot-save option of the plan's current command, `Some("")` for one
    /// with no value, `None` for none and for an engine without a slot cache: the directory the
    /// engine saves slots in, which the prompt cache is prepared against. The one fact that
    /// follows the command through the stages, since the decoration that adds the conversation
    /// directory is the command the cache is prepared for.
    pub(crate) slot_save_path: Option<String>,
    /// Whether the launch runs exactly one slot, the only shape the conversation cache can save
    /// and restore: the engine's parallel-slots option is absent or states its single-slot value
    /// (an unusable value is not one slot). It is not `slots.parallel_slots == Some(1)`, which
    /// reads an absent option as "not stated". `model_slots::launch_is_multi_slot` and
    /// `slots.parallel_slots` answer related questions with other edge rules; a count of one is
    /// one slot in all three, whatever the engine spells zero as (Strata's `--batch 0` and `1`).
    pub(crate) single_slot: bool,
    /// What the arguments say about the knobs of the engine, without sources: it follows from the
    /// built command alone, so a plan made from a command has the same ones as the plan that
    /// resolved it.
    pub(crate) knobs: Vec<KnobValue>,
    /// The credentials the launch reads from the operating-system store: the name of each
    /// `@credential:` value of its environment, in the order of the environment. Names only: a
    /// secret is never part of a plan (`LaunchPlan::materialize` reads it, into a `SecretEnv`).
    pub(crate) credentials: Vec<String>,
}

impl PlanFacts {
    /// Whether the engine keeps its sessions in memory alone: the host of a native Qwen4 pack and
    /// the Muse engine, whose protocols have no disk SAVE/RESTORE.
    fn memory_sessions(&self, spec: &EngineSpec) -> bool {
        spec.kind == crate::backend_kind::BackendKind::Strata
            && (self.muse
                || self.model_artifact.as_deref().is_some_and(|file| {
                    crate::model_file::strata_qwen4::local_pack(std::path::Path::new(file))
                }))
    }

    /// What the launch turns off: what its engine declares to turn off while several slots run
    /// (`ParallelSlotsCapability::disables`), when the launch states more than one slot
    /// ([`ModelSlots::is_several`]), and nothing for a launch that states none, one, or an auto
    /// spelling. The prompt cache, the plan's admission facts and the conversation gate all read
    /// this one answer, so the facts cannot say the cache is off while the daemon saves it.
    pub(crate) fn disabled(&self, spec: &EngineSpec) -> &'static [&'static str] {
        if self.memory_sessions(spec) {
            return &[crate::backend_kind::capabilities::DISABLES_PROMPT_CACHE];
        }
        match spec.caps.parallel_slots {
            Some(capability) if self.slots.is_several() => capability.disables,
            _ => &[],
        }
    }
}

/// What a gateway needs to admit requests to a launch, known before the server is asked: the
/// engine's declarations and the facts of the built command. The post-ready probe replaces the
/// counts with the ones the server reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AdmissionFacts {
    /// What the launch runs at once: the stated count, else the engine's default.
    pub(crate) effective_slots: Option<u32>,
    /// The most tokens one request may use.
    pub(crate) request_ceiling: Option<u32>,
    pub(crate) pool: Pool,
    /// How the context is shared between the slots, as `/models` publishes it (an engine that
    /// replicates its context says so for a launch that states a count).
    pub(crate) policy: Option<SlotPolicy>,
    /// What the server does with a request that finds every slot busy; `None` for an engine that
    /// declares no slot option.
    pub(crate) overload: Option<Overload>,
    /// Whether a request can be sent to one chosen slot.
    pub(crate) pin: bool,
    /// What is turned off for this launch: the engine's list when the launch states more than one
    /// slot, nothing otherwise ([`PlanFacts::disabled`]).
    pub(crate) disables: &'static [&'static str],
    /// The most slots the engine accepts.
    pub(crate) hard_limit: Option<u32>,
}

/// The slot-save value `args` state, for an engine that has a slot cache.
pub(crate) fn slot_save_path_of(spec: &EngineSpec, args: &[String]) -> Option<String> {
    let flags = spec.launch.slot_cache?;
    last_stated_value(args, flags.save_path).map(str::to_owned)
}

#[derive(Clone, Debug)]
pub(crate) struct LaunchPlan {
    spec: &'static EngineSpec,
    build: Arc<EngineBuild>,
    role: LaunchRole,
    stage: PlanStage,
    /// The command as rendered from the catalog; later stages are derived from it, never from
    /// each other.
    built: LaunchCommand,
    /// The command at the current stage. Credential markers stay unresolved.
    command: LaunchCommand,
    /// What the stages after `Built` changed in `built`, in the order they did.
    edits: Vec<AppliedEdit>,
    facts: PlanFacts,
    /// The knob readings with the source of each, from the sources the plan was resolved from.
    /// Empty for a plan made from a command alone, which has no sources.
    knobs: ResolvedKnobs,
}

impl LaunchPlan {
    /// A plan at `Built`: `command` as an adapter rendered it.
    pub(crate) fn at_built(
        spec: &'static EngineSpec,
        build: Arc<EngineBuild>,
        role: LaunchRole,
        command: LaunchCommand,
        facts: PlanFacts,
    ) -> Self {
        Self {
            spec,
            build,
            role,
            stage: PlanStage::Built,
            built: command.clone(),
            command,
            edits: Vec::new(),
            facts,
            knobs: ResolvedKnobs::default(),
        }
    }

    /// This plan with the knob readings of the sources it was resolved from.
    pub(crate) fn with_knobs(self, knobs: ResolvedKnobs) -> Self {
        Self { knobs, ..self }
    }

    /// The findings of the rules that need a fact of the model file (R-02, R-10), judged over
    /// this plan and the `facts` of the file its launch names: warnings that change nothing, kept
    /// on the plan beside the findings of its arguments and handed back for the caller to report.
    /// Resolving a plan reads no file, so the caller that read the model file hands its facts in.
    /// Recording the same facts twice adds no finding twice.
    pub(crate) fn record_file_rule_findings(&mut self, facts: &GgufFacts) -> Vec<Finding> {
        let found = super::file_rules::findings(self, facts);
        for finding in &found {
            if !self.knobs.findings.contains(finding) {
                self.knobs.findings.push(finding.clone());
            }
        }
        found
    }

    /// This plan at `Decorated`: `command` is `built` with `edits` applied. Everything else is
    /// this plan's, so decorating twice is decorating once.
    pub(crate) fn decorated(&self, command: LaunchCommand, edits: Vec<AppliedEdit>) -> Self {
        self.at_stage(PlanStage::Decorated, command, edits)
    }

    /// This plan at `Physical`: `command` is its current command with the engine's listen options
    /// rewritten. The decorations (`edits`) and the facts are this plan's.
    pub(crate) fn physical_stage(&self, command: LaunchCommand) -> Self {
        self.at_stage(PlanStage::Physical, command, self.edits.clone())
    }

    fn at_stage(&self, stage: PlanStage, command: LaunchCommand, edits: Vec<AppliedEdit>) -> Self {
        let mut plan = Self {
            spec: self.spec,
            build: Arc::clone(&self.build),
            role: self.role,
            stage,
            built: self.built.clone(),
            command,
            edits,
            facts: self.facts.clone(),
            knobs: self.knobs.clone(),
        };
        plan.follow_command();
        plan
    }

    /// Brings the facts that describe the current command up to date with it.
    fn follow_command(&mut self) {
        self.facts.slot_save_path = slot_save_path_of(self.spec, &self.command.args);
    }

    /// The command as rendered from the catalog: what `ib dry-run` prints.
    pub(crate) fn built(&self) -> &LaunchCommand {
        &self.built
    }

    /// The command at the current stage.
    pub(crate) fn command(&self) -> &LaunchCommand {
        &self.command
    }

    pub(crate) fn spec(&self) -> &'static EngineSpec {
        self.spec
    }

    /// What the built command states for `field` of `knob`: the value that counts, `None` when
    /// it states none. Read off the command alone, so a plan made from a built command answers as
    /// the plan that resolved it does (the daemon's start paths hold the first kind, which has no
    /// per-source readings).
    pub(crate) fn command_states(&self, knob: Knob, field: &str) -> Option<&str> {
        self.facts
            .knobs
            .iter()
            .rev()
            .find(|value| value.knob == knob && value.field == field)
            .map(|value| value.value.as_str())
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "not used outside tests yet"))]
    pub(crate) fn build(&self) -> &EngineBuild {
        &self.build
    }

    pub(crate) fn role(&self) -> LaunchRole {
        self.role
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "used by the M4 preview"))]
    pub(crate) fn stage(&self) -> PlanStage {
        self.stage
    }

    /// Takes `option` out of the current command, in either spelling with its value, and says so
    /// in `edits` when it was there. For the stages that change the command after the
    /// transforms because they prepare something the plan cannot (the telemetry of an engine).
    pub(crate) fn remove_option(&mut self, option: &str) {
        if !self.has_option(option) {
            return;
        }
        self.command.args = filter_options(&self.command.args, &[option]);
        self.follow_command();
        self.edits.push(AppliedEdit {
            kind: EditKind::Removed,
            option: option.to_owned(),
        });
    }

    /// Adds `option value` at the end of the current command, and says so in `edits`.
    pub(crate) fn append_option(&mut self, option: &str, value: &str) {
        self.command
            .args
            .extend([option.to_owned(), value.to_owned()]);
        self.follow_command();
        self.edits.push(AppliedEdit {
            kind: EditKind::Added,
            option: option.to_owned(),
        });
    }

    /// Whether the current command carries `option`, split or inline (`--opt value` or
    /// `--opt=value`).
    pub(crate) fn has_option(&self, option: &str) -> bool {
        has_option(&self.command.args, option)
    }

    /// What the decorations changed in the built command, in order.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by the M4 preview"))]
    pub(crate) fn edits(&self) -> &[AppliedEdit] {
        &self.edits
    }

    pub(crate) fn facts(&self) -> &PlanFacts {
        &self.facts
    }

    pub(crate) fn supports_session_files(&self) -> bool {
        !self.facts.memory_sessions(self.spec)
    }

    pub(crate) fn supports_conversations(&self) -> bool {
        self.spec.caps.conversation_cache && self.facts.single_slot && self.supports_session_files()
    }

    /// What a gateway admits requests against: see [`AdmissionFacts`].
    pub(crate) fn admission(&self) -> AdmissionFacts {
        let parallel = self.spec.caps.parallel_slots;
        AdmissionFacts {
            effective_slots: self.facts.shape.effective_slots,
            request_ceiling: self.facts.window.request_ceiling,
            pool: self.facts.window.pool,
            policy: self.facts.shape.policy,
            overload: parallel.map(|capability| capability.overload),
            pin: parallel.is_some_and(|capability| capability.pin),
            disables: self.facts.disabled(self.spec),
            // Both Strata Qwen4 formats use the trunk server and allow a single request.
            hard_limit: if self.facts.memory_sessions(self.spec)
                || (self.spec.kind == crate::backend_kind::BackendKind::Strata
                    && self.has_option("--qwen4-trunk"))
            {
                Some(1)
            } else {
                parallel.and_then(|capability| capability.max_slots)
            },
        }
    }

    /// The knob readings of the launch, with the source of each and what a source stated that the
    /// command lacks.
    pub(crate) fn knobs(&self) -> &ResolvedKnobs {
        &self.knobs
    }

    /// What the launch did with a source that the command alone does not show, for the user to
    /// read. Not all of it is printed, see [`Self::printed_precedence`]; only the tests read the
    /// rest.
    #[cfg(test)]
    pub(crate) fn precedence(&self) -> &[PrecedenceNote] {
        &self.knobs.precedence
    }

    /// The notes `ib dry-run`, `ib launch` and `ib doctor` print, each as a `note:`: those of
    /// [`Self::precedence`] that the behaviour register lets be output
    /// ([`PrecedenceNote::is_printed`]).
    pub(crate) fn printed_precedence(&self) -> impl Iterator<Item = &PrecedenceNote> {
        self.knobs
            .precedence
            .iter()
            .filter(|note| note.is_printed())
    }

    /// The launch parameters shown to users, read from the current command.
    #[cfg_attr(not(test), expect(dead_code, reason = "not used outside tests yet"))]
    pub(crate) fn params_json(&self) -> serde_json::Value {
        launch_params_json(&self.command.args)
    }
}
