//! The one-time hand-over of the legacy electricity price to the background service.
//!
//! Before the daemon kept the price timeline, the TUI kept the price in `tui.toml`
//! (`cost.kwh_price_eur`). The price now lives in the daemon, so the dashboard and the window
//! show the same costs. **The first client that hands over an old price wins.** A later one
//! (the window keeps its own old price in `ui.toml`) finds that the daemon already has a price,
//! drops its own old one and sends nothing, so no client ever overwrites the daemon's price with
//! a value from an old file, and a price that was removed never comes back.
//!
//! [`Handover::offer`] is called with every ingested snapshot and acts on the first one that has
//! an `energy` component (an older daemon has no component, which is not a decision, and the
//! file is not looked at at all):
//!
//! - no old price in `tui.toml`: nothing to hand over — the decision is over for this run, and
//!   the file is not read again, so a price typed into it mid-run is not picked up;
//! - the daemon has a price already: the old one is dropped without being sent, and the footer
//!   says so, so that the person can type it again if it was the one they wanted;
//! - the daemon cannot keep a price now (`persistence.status` is not `writable`): wait for a
//!   later snapshot, because a price handed to a memory-only ledger would be lost with the
//!   daemon;
//! - otherwise the price is sent to the daemon as `whole_history`, `if_absent`: the first price
//!   covers everything measured so far, and a second front end that hands its price over at the
//!   same moment changes nothing (it is told `applied: false` and still takes its key out).
//!
//! A hand-over is tried once per run. A failed send is the daemon's to answer, not ours to
//! hammer: the key stays, and the next run tries again.

use super::config::load_kwh_price_from;
use crate::protocol::energy::{EnergyDto, PersistenceStatus};
use std::path::{Path, PathBuf};

/// What the hand-over does with the old price, once it has decided.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HandoverAction {
    /// The daemon has a price: the old one is dropped, nothing is sent, the footer says so.
    Drop(f64),
    /// The daemon holds no price and can keep one: send it.
    Send(f64),
}

/// The footer's words for a price the service already had: the older one was dropped, not
/// moved.
pub(crate) fn dropped_words(price: f64) -> String {
    format!(
        "the older price {} in tui.toml was not handed over: the background service already has a price",
        super::derive::price(price, "EUR")
    )
}

/// The hand-over of the TUI's old price, as a decision from what the daemon says.
pub(crate) struct Handover {
    /// The settings file the old price would sit in; `None` in the tests until the cockpit sets
    /// it, and a decision that cannot look at a file is no decision.
    settings_path: Option<PathBuf>,
    /// The hand-over is over for this run: nothing to do, dropped, or sent.
    done: bool,
}

impl Handover {
    pub(crate) fn new() -> Self {
        Self {
            settings_path: None,
            done: false,
        }
    }

    /// Where the settings live; the loop learns that once, before the first snapshot.
    pub(crate) fn settings(&mut self, path: Option<PathBuf>) {
        self.settings_path = path;
    }

    /// The settings file the hand-over reads and removes the key from, if it has one.
    pub(crate) fn settings_path(&self) -> Option<&Path> {
        self.settings_path.as_deref()
    }

    /// Looks at one snapshot. A snapshot without an `energy` component (a daemon of an older
    /// build) is not a decision, and the file is not looked at at all.
    pub(crate) fn offer(&mut self, energy: Option<&EnergyDto>) -> Option<HandoverAction> {
        if self.done {
            return None;
        }
        let energy = energy?;
        let price = match self.settings_path.as_deref() {
            Some(path) => load_kwh_price_from(path),
            None => None,
        };
        match price {
            // No old price is no hand-over, and the file is not read again for this run.
            None => {
                self.done = true;
                None
            }
            Some(price) if energy.tariff.is_some() => {
                self.done = true;
                Some(HandoverAction::Drop(price))
            }
            Some(price) if energy.persistence.status == PersistenceStatus::Writable => {
                self.done = true;
                Some(HandoverAction::Send(price))
            }
            // The daemon cannot keep a price now: wait for a later snapshot.
            Some(_) => None,
        }
    }
}

impl Default for Handover {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::energy::{DashboardTariffDto, EnergyPersistenceDto, SourcesDto};

    fn facts(tariff: bool, status: &str) -> EnergyDto {
        let tariff = tariff.then_some(DashboardTariffDto {
            per_kwh: 0.3,
            currency: "EUR".to_string(),
            since_ms: 0,
        });
        EnergyDto {
            tariff,
            sources: SourcesDto::default(),
            persistence: EnergyPersistenceDto {
                status: match status {
                    "writable" => PersistenceStatus::Writable,
                    "memory_only" => PersistenceStatus::MemoryOnly,
                    _ => PersistenceStatus::Failed,
                },
                error: None,
            },
            recorded_since_ms: None,
        }
    }

    /// The decision follows the daemon's price and what it can keep, once per run.
    #[test]
    fn the_decision_follows_the_daemons_price_and_what_it_can_keep() {
        let temp = crate::testkit::TempDir::new("tui-handover");
        let path = temp.join("tui.toml");
        std::fs::write(&path, "[cost]\nkwh_price_eur = 0.32\n").unwrap();
        let writable = facts(false, "writable");
        let priced = facts(true, "writable");
        let memory = facts(false, "memory_only");
        let failed = facts(false, "failed");

        let mut handover = Handover::new();
        handover.settings(Some(path.clone()));
        // No old price is no decision at all.
        let mut bare = Handover::new();
        bare.settings(Some(temp.join("absent.toml")));
        assert_eq!(bare.offer(Some(&writable)), None);

        // A snapshot without the energy component is not a decision: it stays open.
        assert_eq!(handover.offer(None), None);
        // The daemon has no price and can keep one: send.
        assert_eq!(
            handover.offer(Some(&writable)),
            Some(HandoverAction::Send(0.32))
        );
        // Once per run.
        assert_eq!(handover.offer(Some(&writable)), None);

        // The daemon has a price: drop, and say so.
        let mut handover = Handover::new();
        handover.settings(Some(path.clone()));
        assert_eq!(
            handover.offer(Some(&priced)),
            Some(HandoverAction::Drop(0.32))
        );
        assert_eq!(handover.offer(Some(&writable)), None);

        // The daemon cannot keep a price now: wait, and try again at the next snapshot.
        let mut handover = Handover::new();
        handover.settings(Some(path));
        assert_eq!(handover.offer(Some(&memory)), None);
        assert_eq!(handover.offer(Some(&failed)), None);
        assert_eq!(
            handover.offer(Some(&writable)),
            Some(HandoverAction::Send(0.32))
        );

        // A file that is not TOML holds no price: nothing to hand over.
        let broken = temp.join("broken.toml");
        std::fs::write(&broken, "[cost\nnot toml").unwrap();
        let mut handover = Handover::new();
        handover.settings(Some(broken));
        assert_eq!(
            handover.offer(Some(&writable)),
            None,
            "a file that is not TOML has no price"
        );
    }

    /// A file that holds no price ends the hand-over for the run: the file is not read again,
    /// so a price typed into it mid-run is not picked up.
    #[test]
    fn a_file_without_a_price_is_not_read_again() {
        let temp = crate::testkit::TempDir::new("tui-handover-no-price");
        let path = temp.join("tui.toml");
        std::fs::write(&path, "[cost]\n").unwrap();
        let writable = facts(false, "writable");
        let mut handover = Handover::new();
        handover.settings(Some(path.clone()));
        // Nothing to hand over...
        assert_eq!(handover.offer(Some(&writable)), None);
        // ...and the file is not looked at again.
        std::fs::write(&path, "[cost]\nkwh_price_eur = 0.5\n").unwrap();
        assert_eq!(
            handover.offer(Some(&writable)),
            None,
            "a price typed into the file mid-run is not picked up"
        );
    }

    /// The price the hand-over sends is the one the file holds, to its last decimal.
    #[test]
    fn the_price_of_a_file_is_the_price_the_handover_sends() {
        let temp = crate::testkit::TempDir::new("tui-handover-price");
        let path = temp.join("tui.toml");
        std::fs::write(&path, "[cost]\nkwh_price_eur = 0.3285\n").unwrap();
        let mut handover = Handover::new();
        handover.settings(Some(path));
        let writable = facts(false, "writable");
        assert_eq!(
            handover.offer(Some(&writable)),
            Some(HandoverAction::Send(0.3285))
        );
    }
}
