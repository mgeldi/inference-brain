//! The `fit` object the plane writes into every row of the model list it publishes (T-09G).
//!
//! The model list is the supervisor's cached document: its rows carry the figures of the launch
//! (`vram_estimate_mib`, `offloads_weights`, `artifact_bytes`, and the parts of the estimate the
//! supervisor worked out of the launch's plan) and no reading of the machine, because building it
//! runs under the Supervisor lock and reads no GPU. The machine is the plane's own: the board
//! sample of the same publish, beside the system memory of the host. This module puts the two
//! together once per publish, so every reader of `GET /models`, of the `models` part of
//! `GET /dashboard`, and of the desktop shell's poll of it gets one verdict per row, judged by
//! `launcher::fit` with the OOM preflight's rules.
//!
//! Nothing is read here: the board is the DTO the publish carries and the host's memory is a
//! figure the caller read **outside every lock**. Judging a row costs a comparison of the row's
//! parts with the card's budget, which is why this may run at the refresh's pace. A row of a daemon
//! that has not read the card answers `unknown`, with the card's figures absent from the list's
//! `fit_machine` — never a guess, and never a zero.
//!
//! The verdicts are part of the list's bytes, and the list is held back from a client that names
//! its revision (`/dashboard?models_rev=`), so a verdict that changes must move the revision the
//! plane serves. The cache's own revision cannot: it moves with the cache's JSON, which holds no
//! verdict. [`FitLedger`] remembers the verdict and the split of every row of the last list this
//! module judged and counts the passes that changed any of them; the snapshot serves that count
//! added to the cache's revision. The card's figures (`fit_machine`) are not counted: they move
//! with every MiB of free memory, and a list re-sent for each would be sent on every poll. They
//! stand beside `gpu` in the dashboard, outside the list a client holds back, so a poll that
//! answers `unchanged` for the list still carries the card as it is now (T-09G2).
//!
//! The rows of the cached list keep `fit: null`: the supervisor's own listing, the public
//! inference port's rows (the allow-list of `protocol::routing::PublicModelRow`) and the
//! diagnostics export's model rows are not this module's surface and carry no verdict.

use super::snapshot::PublishedSnapshot;
use crate::launcher::fit::{fit_machine, row_fit, row_memory};
use crate::protocol::models::{FitCommitDto, FitSplitDto, FitVerdict, ModelRowDto};

/// What the last judged list said of every row, and how many passes changed it.
#[derive(Debug, Default)]
pub(super) struct FitLedger {
    judged: Vec<(FitVerdict, Option<FitSplitDto>, Option<FitCommitDto>)>,
    generation: u64,
}

impl FitLedger {
    /// Notes the verdicts of `rows`, which `apply_fit` has just written: the generation moves when
    /// any row's verdict or split is not what the previous list said, or the rows are not the same
    /// number. Rows that change place or name move the cache's revision, which the snapshot serves
    /// beside this one.
    fn note(&mut self, rows: &[ModelRowDto]) {
        let judged: Vec<_> = rows
            .iter()
            .map(|row| {
                row.fit.map_or((FitVerdict::Unknown, None, None), |fit| {
                    (fit.verdict, fit.split, fit.commit_tight)
                })
            })
            .collect();
        if judged != self.judged {
            self.judged = judged;
            self.generation = self.generation.saturating_add(1);
        }
    }

    /// The number of passes that changed a verdict or a split; `0` before the first.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
}

/// Every row of the snapshot's model list, judged against the board the snapshot publishes and
/// `ram_total_bytes` of system memory, and the card the list was judged against beside them. A row
/// already carrying a `fit` gets it written again: the verdict is the current board's, and one row
/// of one document never states two of them.
pub(super) fn apply_fit(
    snapshot: &mut PublishedSnapshot,
    ram_total_bytes: Option<u64>,
    commit_free_mib: Option<u64>,
) {
    let memory = row_memory(&snapshot.gpu, ram_total_bytes, commit_free_mib);
    for row in &mut snapshot.models.models {
        let fit = row_fit(row, &memory);
        row.fit = Some(fit);
    }
    snapshot.models.fit_machine = Some(fit_machine(&memory));
    snapshot.fit_ledger.note(&snapshot.models.models);
}
