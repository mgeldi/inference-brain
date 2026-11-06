//! The cockpit: the interactive terminal screen of `ib` (ratatui), over the data in `tui`.
//!
//! The loop and the terminal are in `app`; what is open, selected and charted is `state`; the
//! typed model the views render is `model`, built once per snapshot from the daemon's documents,
//! with the pure metrics and formatting in `derive`. Input goes through the key table (`keys`) and
//! the pop-ups (`overlays`: model picker, tune, settings, debug and the confirmation); what a
//! switch's memory preflight is worth on screen is `preflight`. Drawing is `view`, placed by
//! `layout` for the terminal's size, from the small pieces in `widgets`, `gauge` and `plot` and
//! the palette in `theme` and `colors`; `speed_history` keeps the last hour behind the SPEED
//! chart, and `config` reads the cockpit's own settings file, `tui.toml`.
//!
//! The views are pure: a model and a state in, a buffer out, which is how the tests render and
//! compare them. The cockpit never starts or stops a model by itself; it asks the daemon through
//! `tui::actions`.

pub(crate) mod app;
#[cfg(test)]
mod app_tests;
pub(crate) mod colors;
#[cfg(test)]
mod colour_tests;
pub(crate) mod config;
#[cfg(all(test, unix))]
mod config_staging_tests;
#[cfg(test)]
mod config_tests;
pub(crate) mod derive;
#[cfg(test)]
mod derive_tests;
pub(crate) mod energy;
pub(crate) mod energy_handover;
#[cfg(test)]
mod energy_tests;
#[cfg(test)]
mod fetch_tests;
#[cfg(test)]
mod gateway_view_tests;
pub(crate) mod gauge;
#[cfg(test)]
mod gauge_tests;
#[cfg(test)]
mod helpers_tests;
pub(crate) mod keys;
#[cfg(test)]
mod keys_tests;

pub(crate) mod layout;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod lease_borrower_tests;
#[cfg(test)]
mod limits_tests;
pub(crate) mod loans;
pub(crate) mod model;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod overlay_tests;
pub(crate) mod overlays;
pub(crate) mod plot;
#[cfg(test)]
mod plot_tests;
mod preflight;
#[cfg(test)]
mod preflight_tests;
pub(crate) mod speed_history;
#[cfg(test)]
mod speed_history_tests;
pub(crate) mod state;
#[cfg(test)]
mod status_words_tests;
pub(crate) mod theme;
#[cfg(test)]
mod theme_tests;
pub(crate) mod view;
#[cfg(test)]
mod view_tests;
pub(crate) mod widgets;
#[cfg(test)]
mod widgets_tests;
