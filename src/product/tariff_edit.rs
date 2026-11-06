//! The electricity price edit a front end asks for: one price in one currency, from now on or for
//! the whole history, or the removal of every price.
//!
//! [`TariffEdit`] is the request of `ControlAction::SetTariff`; `ControlAction::ClearTariff`
//! carries nothing. The daemon owns the price timeline (`POST /energy/tariff`, `energy::tariff`),
//! so this type only checks what the daemon would refuse and writes the body the route reads:
//! [`TariffEdit::body`] validates the amount and the currency with the daemon's own validators
//! (`PricePerKwh`, `Currency`) before anything is sent, and [`clear_body`] is the removal.
//! `if_absent` is the handover of a price an older window kept in its own file: the daemon
//! applies it only when it has no price yet.

use crate::energy::tariff::{Currency, PriceError, PricePerKwh};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The body of `POST /energy/tariff` that removes every price.
pub(crate) fn clear_body() -> Value {
    json!({ "clear": true })
}

/// From when a new price holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TariffApplies {
    /// From this moment on; what was measured before keeps the price it had.
    #[default]
    FromNow,
    /// For everything that was ever measured: the earlier prices are replaced.
    WholeHistory,
}

impl TariffApplies {
    /// The word the route reads.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FromNow => "from_now",
            Self::WholeHistory => "whole_history",
        }
    }
}

/// One edit of the electricity price. On the wire its fields sit beside the `action` tag.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TariffEdit {
    /// What one kilowatt hour costs, in `currency`: zero or more and at most ten.
    pub per_kwh: f64,
    /// A currency code of three letters; the euro when absent.
    #[serde(default = "default_currency")]
    pub currency: String,
    /// From when the price holds.
    #[serde(default)]
    pub applies: TariffApplies,
    /// Apply it only when the daemon has no price yet (the handover of an old window's price).
    #[serde(default)]
    pub if_absent: bool,
}

fn default_currency() -> String {
    Currency::default().to_string()
}

impl TariffEdit {
    /// The body of `POST /energy/tariff` for this edit, or why the daemon would refuse it.
    pub(crate) fn body(&self) -> Result<Value, PriceError> {
        let price = PricePerKwh::new(self.per_kwh)?;
        let currency: Currency = self.currency.parse()?;
        Ok(json!({
            "per_kwh": price.get(),
            "currency": currency.as_str(),
            "applies": self.applies.as_str(),
            "if_absent": self.if_absent,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(per_kwh: f64, currency: &str) -> TariffEdit {
        TariffEdit {
            per_kwh,
            currency: currency.to_owned(),
            applies: TariffApplies::FromNow,
            if_absent: false,
        }
    }

    #[test]
    fn the_body_is_what_the_daemon_route_reads() {
        let body = edit(0.32, "chf").body().unwrap();

        assert_eq!(
            body,
            json!({"per_kwh": 0.32, "currency": "CHF", "applies": "from_now", "if_absent": false})
        );
        let whole = TariffEdit {
            applies: TariffApplies::WholeHistory,
            if_absent: true,
            ..edit(0.0, "EUR")
        };
        assert_eq!(whole.body().unwrap()["applies"], "whole_history");
        assert_eq!(whole.body().unwrap()["if_absent"], true);
    }

    #[test]
    fn a_price_or_currency_the_daemon_refuses_is_refused_before_it_is_sent() {
        for (amount, code) in [
            (-0.01, "EUR"),
            (10.01, "EUR"),
            (f64::NAN, "EUR"),
            (0.3, "EU"),
            (0.3, "E1R"),
        ] {
            assert!(edit(amount, code).body().is_err(), "{amount} {code}");
        }
    }

    #[test]
    fn the_wire_form_has_defaults_for_the_currency_the_scope_and_the_handover() {
        let parsed: TariffEdit = serde_json::from_str(r#"{"per_kwh":0.3}"#).unwrap();

        assert_eq!(parsed, edit(0.3, "EUR"));
        assert!(serde_json::from_str::<TariffEdit>(r#"{"per_kwh":0.3,"from":1}"#).is_err());
        assert!(serde_json::from_str::<TariffEdit>(r#"{"currency":"EUR"}"#).is_err());
        assert_eq!(
            serde_json::to_value(edit(0.3, "EUR")).unwrap(),
            json!({"per_kwh": 0.3, "currency": "EUR", "applies": "from_now", "if_absent": false})
        );
    }
}
