//! The supervisor's side of the OOM preflight: what a `/switch` asks of it, and what it does with
//! the verdict. The judgement is `launcher::preflight`; this module measures the machine for a
//! switch that can be judged (`ask_for_switch`), refuses a launch that cannot fit before anything
//! is stopped, and records a warning as an event.
//!
//! Everything slow happens before the Supervisor lock: the plan is resolved from a snapshot, the
//! weights file is weighed, the model file's metadata is read for the cache dimensions, and the
//! card is read (`MemoryFacts::sample`), with the device memory
//! of the outgoing primary counted as free. A switch that cannot be judged (an engine that maps
//! its weights, a launch that offloads, a refused lifecycle) never reads the GPU. Only a `/switch`
//! asks: a restart, a fallback and a wake start what already ran or what the operator chose.
//!
//! What a finding says goes to the reply as a `PreflightFinding`: the daemon's sentence, and the
//! figures it was written from (`protocol::preflight`). The route writes the first as its
//! `preflight` line and the second as the typed `preflight_facts` object, on a warning, on the
//! reply of an override that was needed, and on the `409` that refuses the launch. The warning's
//! own event carries both too: the sentence as its message and the figures as its
//! `preflight_facts`, so the events list says the same finding in numbers, not only in the
//! daemon's English. A refusal is decided by the **verdict**, before any figure is read: the
//! figures ride the refusal and are never its condition, which is why `Preflight::facts` is
//! total. An override is a second request that measures the machine again, so its reply carries
//! the figures of its own check.

use super::{EventKind, EventSeverity, EventSubject, Supervisor, SupervisorError};
use crate::launch::LaunchRequest;
use crate::launch::kv_shape::KvShape;
use crate::launch::plan::LaunchPlan;
use crate::launch::projector::ProjectorBytes;
use crate::launcher::preflight::{MemoryFacts, OVERRODE_TAIL, PreflightVerdict};
use crate::platform::host::GpuProbe;
use crate::protocol::preflight::PreflightFacts;
use crate::sync::LockExt;
use std::sync::{Arc, Mutex};

/// Whether a launch is checked against the memory of the machine, and with what.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum PreflightAsk {
    /// The launch is not checked.
    #[default]
    Skip,
    /// The launch, whose weights weigh `weights_bytes`, whose card holds a projector of
    /// `projector` and whose model file states the cache dimensions `shape` (`None`: the file was
    /// not read or states too little), is checked against `memory`; a block is refused unless
    /// `overridden`.
    Check {
        memory: Box<MemoryFacts>,
        weights_bytes: u64,
        projector: ProjectorBytes,
        shape: Option<KvShape>,
        overridden: bool,
    },
}

/// What `request` asks of the preflight: a check, with the machine measured now, when the launch
/// can be judged (`LaunchPlan::judgeable_artifacts`) and the lifecycle is not refused; else nothing,
/// and the GPU is not read. Takes the lock only to copy what it needs.
pub(crate) fn ask_for_switch(
    supervisor: &Mutex<Supervisor>,
    request: &LaunchRequest,
    overridden: bool,
) -> PreflightAsk {
    let (inputs, gpu, outgoing) = {
        let guard = supervisor.lock_recover();
        if guard.ensure_primary_lifecycle_available().is_err() {
            return PreflightAsk::Skip;
        }
        (
            guard.launch_inputs(),
            guard.gpu_probe(),
            guard.outgoing_pid(),
        )
    };
    let Some(files) = inputs.judgeable_artifacts(request) else {
        return PreflightAsk::Skip;
    };
    PreflightAsk::Check {
        memory: Box::new(MemoryFacts::sample(&*gpu, outgoing)),
        weights_bytes: files.weights_bytes,
        projector: files.projector,
        shape: files.shape,
        overridden,
    }
}

impl Supervisor {
    /// The GPU seam, for a route that measures the memory outside the lock.
    pub(super) fn gpu_probe(&self) -> Arc<dyn GpuProbe> {
        Arc::clone(&self.host.gpu)
    }

    /// The process the switch is about to stop, whose device memory the new model gets.
    fn outgoing_pid(&self) -> Option<crate::units::Pid> {
        self.primary.pid()
    }

    /// Judges `plan` as `ask` says. A launch that cannot fit is refused (`PreflightBlocked`)
    /// before anything stops, unless the request overrode it; a warning, and an override that was
    /// needed, are recorded as an event. The finding is what the reply carries: its line, and the
    /// figures the line was written from.
    pub(super) fn preflight_launch(
        &self,
        plan: &LaunchPlan,
        ask: &PreflightAsk,
    ) -> Result<Option<PreflightFinding>, SupervisorError> {
        let PreflightAsk::Check {
            memory,
            weights_bytes,
            projector,
            shape,
            overridden,
        } = ask
        else {
            return Ok(None);
        };
        let preflight = plan.preflight_shaped(Some(*weights_bytes), *projector, *shape, memory);
        // The verdict decides a refusal, on its own and before any figure is read: a launch whose
        // weights cannot fit is refused here, whatever the host reported of the free memory. The
        // figures ride the refusal, they are not its condition.
        if let PreflightVerdict::Block {
            weights_mib,
            machine_mib,
        } = preflight.verdict
            && !overridden
        {
            return Err(SupervisorError::PreflightBlocked {
                model: preflight.model.clone(),
                weights_mib,
                machine_mib,
                facts: Box::new(preflight.facts(memory, *weights_bytes)),
            });
        }
        // The line is what says that this verdict has a finding: a launch that fits, or is not
        // judged, answers with neither words nor figures. Its figures are the same measuring.
        let Some(report) = preflight.report() else {
            return Ok(None);
        };
        let facts = preflight.facts(memory, *weights_bytes);
        // What the line says is true whatever the start then does: the request overrode it.
        let line = if preflight.blocks() {
            format!("{report}{OVERRODE_TAIL}")
        } else {
            report
        };
        self.record_event(
            EventKind::PreflightWarning,
            EventSeverity::Warn,
            line.clone(),
            EventSubject::model(Some(preflight.model)).with_preflight_facts(facts.clone()),
        );
        Ok(Some(PreflightFinding { line, facts }))
    }
}

/// What one preflight finding puts on the wire: the daemon's own sentence, and the figures of the
/// check that wrote it. Both ride the reply, beside each other: `preflight` and
/// `preflight_facts`, on a warning and on the `409` of a block the request overrode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreflightFinding {
    pub(crate) line: String,
    pub(crate) facts: PreflightFacts,
}
