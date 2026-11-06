//! The electricity price of the cost estimate: what one kilowatt hour costs, and in which currency.
//!
//! The price is the background service's tariff (`POST /energy/tariff`), not a preference of the
//! window; the validators moved to `energy::tariff` and are re-exported here, so the window's
//! prefs (`ui.toml` `energy_price`, `energy_currency`, read once to hand an old price over) and the
//! daemon refuse the same values: [`PricePerKwh`] is finite, not negative and at most
//! [`PricePerKwh::MAX`], and [`Currency`] is three letters.

pub use crate::energy::tariff::{Currency, PriceError, PricePerKwh};
