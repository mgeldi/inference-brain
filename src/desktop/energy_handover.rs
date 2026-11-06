//! The one-time hand-over of an old electricity price to the background service.
//!
//! Before the daemon kept the price timeline, the window kept the price in `ui.toml`
//! (`energy_price`, `energy_currency`). The price now lives in the daemon, so the terminal
//! dashboard and the window show the same costs; a person who set one in the window before keeps
//! it. **The first client that hands over an old price wins.** A later one (the terminal dashboard
//! has its own old price in `tui.toml`) finds that the daemon already has a price, drops its own
//! old one and sends nothing, so no client ever overwrites the daemon's price with a value from an
//! old file, and a price that was removed never comes back.
//!
//! [`Handover::offer`] is called with every dashboard the poller reads and acts on the first one
//! that has an `energy` component:
//!
//! - no old price in `ui.toml`: nothing to hand over;
//! - the daemon has a price already: the old one is dropped without being sent, and the log says so
//!   (`desktop.log`), so that the person can type it again if it was the one they wanted;
//! - the daemon cannot keep a price now (`persistence.status` is not `writable`): wait for a later
//!   dashboard, because a price handed to a memory-only ledger would be lost with the daemon;
//! - otherwise the price is sent straight to the socket as `{"applies":"whole_history",
//!   "if_absent":true}`: the first price covers everything measured so far, and a second front end
//!   that hands its price over at the same moment changes nothing (it is told `applied: false`
//!   and still takes its key out). On a 200 the two keys leave `ui.toml` (every other key stays);
//!   on any failure they stay, and the next start tries again.
//!
//! A hand-over is tried once per core. Every change of `ui.toml` goes through
//! [`PrefsCell::change`](super::prefs::PrefsCell::change), which reads the values, writes the file
//! and stores them in one turn, so the window's own write and the removal of the price never work
//! from a copy the other has replaced. The socket is talked to with no lock held. Every line it
//! says goes to `desktop.log` (`shell_log::note`, through `Tuning::say`).

use super::dashboard::DashboardView;
use super::prefs::{PrefsCell, UiPrefs};
use crate::protocol::client::ControlClient;
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long the daemon has to write the price.
const HANDOVER_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether the ledger can keep what it is told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Persistence {
    Writable,
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PersistenceFacts {
    status: Persistence,
}

/// The part of the dashboard's `energy` component the hand-over reads.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EnergyFacts {
    tariff: Option<serde::de::IgnoredAny>,
    persistence: PersistenceFacts,
}

/// What to do with the old price, given what the daemon says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Nothing to hand over, or nothing to wait for.
    Nothing,
    /// Look again at the next dashboard.
    Wait,
    /// The daemon has a price: drop the old one.
    Drop,
    /// Send it.
    Send,
}

/// The decision for an old price of the window, as a function of the daemon's facts.
fn step(has_old_price: bool, facts: &EnergyFacts) -> Step {
    if !has_old_price {
        Step::Nothing
    } else if facts.tariff.is_some() {
        Step::Drop
    } else if facts.persistence.status == Persistence::Writable {
        Step::Send
    } else {
        Step::Wait
    }
}

/// Where the lines go: the log of the shell. A test says its own.
type Say = fn(&str);

/// The hand-over of one core's old price.
pub(crate) struct Handover {
    client: ControlClient,
    prefs_path: PathBuf,
    prefs: Arc<PrefsCell>,
    say: Say,
    done: AtomicBool,
}

impl Handover {
    /// A hand-over over the daemon's `socket`, for the preferences the core keeps at `prefs_path`,
    /// whose lines go to `say` (the shell's log, `shell_log::note`, in a run).
    pub(crate) fn saying(
        socket: &Path,
        prefs_path: PathBuf,
        prefs: Arc<PrefsCell>,
        say: Say,
    ) -> Self {
        Self {
            client: ControlClient::new(socket),
            prefs_path,
            prefs,
            say,
            done: AtomicBool::new(false),
        }
    }

    /// Looks at one dashboard. A dashboard without an `energy` component (a daemon of an older
    /// build) is not a decision.
    pub(crate) fn offer(&self, view: &DashboardView) {
        if self.done.load(Ordering::Acquire) {
            return;
        }
        let Some(component) = view.component("energy") else {
            return;
        };
        let Ok(facts) = serde_json::from_value::<EnergyFacts>(component) else {
            return;
        };
        let held = self.prefs.get();
        match step(held.energy_price.is_some(), &facts) {
            Step::Wait => {}
            Step::Nothing => self.done.store(true, Ordering::Release),
            Step::Drop => {
                self.done.store(true, Ordering::Release);
                self.said(
                    &held,
                    "was not handed over: the background service already has a price",
                );
                self.forget();
            }
            Step::Send => {
                self.done.store(true, Ordering::Release);
                self.send(&held);
            }
        }
    }

    /// Says what became of the older price: its amount and currency are the only things named.
    fn said(&self, held: &UiPrefs, what: &str) {
        let price = held
            .energy_price
            .map_or_else(String::new, |price| price.get().to_string());
        (self.say)(&format!(
            "[inference-brain desktop] the older electricity price {price} {} in ui.toml {what}",
            held.energy_currency
        ));
    }

    /// Posts the old price; the keys leave `ui.toml` only on a 2xx.
    fn send(&self, held: &UiPrefs) {
        let Some(price) = held.energy_price else {
            return;
        };
        let body = json!({
            "per_kwh": price.get(),
            "currency": held.energy_currency.as_str(),
            "applies": "whole_history",
            "if_absent": true,
        });
        match self
            .client
            .post_text("/energy/tariff", &body, HANDOVER_TIMEOUT)
        {
            Ok(_) => {
                self.said(held, "was handed over to the background service");
                self.forget();
            }
            Err(error) => self.said(
                held,
                &format!("stays: the background service did not take it ({error})"),
            ),
        }
    }

    /// Takes the price out of `ui.toml` and out of the run's preferences, keeping every other
    /// preference as it is now.
    fn forget(&self) {
        let result = self.prefs.change(&self.prefs_path, |current| UiPrefs {
            energy_price: None,
            ..current
        });
        if let Err(error) = result {
            (self.say)(&format!(
                "[inference-brain desktop] the older electricity price stays in ui.toml ({error})"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(json: &str) -> EnergyFacts {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn the_decision_follows_the_daemons_price_and_what_it_can_keep() {
        let writable = facts(r#"{"tariff":null,"persistence":{"status":"writable"}}"#);
        let priced = facts(r#"{"tariff":{"per_kwh":0.3},"persistence":{"status":"writable"}}"#);
        let memory = facts(r#"{"tariff":null,"persistence":{"status":"memory_only"}}"#);
        let locked = facts(r#"{"persistence":{"status":"locked"}}"#);

        assert_eq!(step(true, &writable), Step::Send);
        assert_eq!(step(true, &priced), Step::Drop);
        assert_eq!(step(true, &memory), Step::Wait);
        assert_eq!(step(true, &locked), Step::Wait);
        assert_eq!(step(false, &writable), Step::Nothing);
        assert_eq!(
            step(true, &facts("{}")),
            Step::Wait,
            "nothing said is not writable"
        );
        assert_eq!(
            step(true, &facts(r#"{"persistence":{"status":"a_new_word"}}"#)),
            Step::Wait
        );
    }
}
