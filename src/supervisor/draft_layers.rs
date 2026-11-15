//! The warning of a Strata launch that runs without the draft layers its row names: the row's
//! `--mtp` folder is missing or incomplete, so the launch left it off the line
//! (`backends::strata_mtp`) and the model is slower. The build of the line is pure and silent, so
//! the warning is recorded here, where a started launch is installed, and nowhere a line is only
//! built (`ib dry-run`, `ib doctor`, the fit, a listing).
//!
//! It is said once per run for each model, folder and problem ([`DraftLayerNotes::tell`]), the
//! way `writeback::WritebackNotes` says its note: a model that sleeps and wakes all day starts
//! many times on the same broken folder, and the event log says it once. A different problem or
//! folder of the same model is a new warning. The set is behind one `Mutex`, read through
//! `LockExt`; the guard is taken for one `insert` and is gone before the event is recorded.

use super::Supervisor;
use super::events::EventSubject;
use crate::backends::strata_mtp::dropped;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use std::collections::HashSet;
use std::sync::Mutex;

/// The warnings this run has said, by their sentence: it names the model, the folder and what is
/// wrong with it.
#[derive(Debug, Default)]
pub(super) struct DraftLayerNotes {
    told: Mutex<HashSet<String>>,
}

impl DraftLayerNotes {
    /// True when `sentence` is told by this call and false when this run told it before. A
    /// catalog reload keeps the set.
    fn tell(&self, sentence: &str) -> bool {
        self.told.lock_recover().insert(sentence.to_owned())
    }
}

impl Supervisor {
    /// Records `draft_layers_unavailable` (a warning) for the launch that was just installed as
    /// the primary, when its row names an `--mtp` folder the launch left off the line and this run
    /// has not said that of this model and folder yet. A launch that names none, or whose folder
    /// is complete, records nothing.
    pub(super) fn report_dropped_draft_layers(&self) {
        let built = self.primary.built();
        let Some(dropped) = built.and_then(|built| dropped(&self.config, built)) else {
            return;
        };
        let sentence = dropped.to_string();
        if !self.draft_layer_notes.tell(&sentence) {
            return;
        }
        self.record_event(
            EventKind::DraftLayersUnavailable,
            EventSeverity::Warn,
            sentence,
            EventSubject::model(self.primary.model.clone()).with_pid(self.primary.pid()),
        );
    }
}
