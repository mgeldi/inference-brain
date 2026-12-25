//! Inference Brain: the local inference supervisor, its control plane and the desktop product
//! services. The binary (`ib`) is a thin `main` over this library; the desktop app is the Tauri
//! shell (`desktop/src-tauri`), a program of its own that links the same library.
//!
//! Public API: `backend_kind`, `cli`, `desktop` and `product`.
//! Every other module is an internal of the crate (`pub(crate)`).
//!
//! The modules sit in layers, and an edge may only go to the same or a lower layer. The module
//! map in `docs/architecture.md` gives each module's layer and purpose, and
//! `tests/test_architecture.py` enforces it. To start reading: `daemon` (the control-socket
//! server), `control_protocol` (the routes), `supervisor` (the model lifecycle), `backends` (one
//! adapter per backend), `cli`, `app` and `tui` (the front ends). `testkit` and `test_ports` are
//! declared here for test builds only.

// Rule 1: tests may unwrap and expect, a failed unwrap is the test failing. `clippy.toml` exempts
// `#[test]` functions and `#[cfg(test)]` modules, but not helpers behind `#[cfg(all(test, unix))]`,
// so the exemption is stated once for the whole test build. The non-test build keeps the deny.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
#![cfg_attr(test, allow(clippy::too_many_lines))] // linear scenario bodies

pub mod backend_kind;
pub mod cli;
pub mod desktop;
pub mod product;

pub(crate) mod active_energy;
pub(crate) mod app;
pub(crate) mod args;
pub(crate) mod backend_http;
pub(crate) mod backend_shutdown;
pub(crate) mod backends;
pub(crate) mod cache_writeback;
pub(crate) mod clock;
pub(crate) mod config;
pub(crate) mod config_edit;
pub(crate) mod context_probe;
pub(crate) mod control_error;
pub(crate) mod control_http;
pub(crate) mod control_plane;
pub(crate) mod control_protocol;
pub(crate) mod conversation_cache;
pub(crate) mod credentials;
pub(crate) mod daemon;
pub(crate) mod daemon_launch;
pub(crate) mod doctor;
pub(crate) mod electricity;
pub(crate) mod energy;
pub(crate) mod file_memo;
pub(crate) mod gpu;
pub(crate) mod gpu_lease;
pub(crate) mod hibernation;
pub(crate) mod hibernation_policy;
pub(crate) mod host_config;
pub(crate) mod host_performance;
pub(crate) mod host_power;
pub(crate) mod http_lite;
pub(crate) mod human;
pub(crate) mod ident;
pub(crate) mod identity;
pub(crate) mod inference_gateway;
pub(crate) mod last_model;
pub(crate) mod launch;
pub(crate) mod launcher;
pub(crate) mod model_file;
pub(crate) mod model_history;
pub(crate) mod model_profile;
pub(crate) mod model_slots;
pub(crate) mod performance;
pub(crate) mod platform;
pub(crate) mod pre_start_hook;
pub(crate) mod preflight_facts;
pub(crate) mod process_lifecycle;
pub(crate) mod profile_edit;
pub(crate) mod prompt_cache;
pub(crate) mod protocol;
pub(crate) mod raw_logs;
pub(crate) mod readiness;
pub(crate) mod request_history;
pub(crate) mod runtime_modes;
pub(crate) mod supervisor;
pub(crate) mod sync;
pub(crate) mod telemetry;
pub(crate) mod telemetry_history;
#[cfg(all(test, unix))]
pub(crate) mod test_ports;
#[cfg(test)]
pub(crate) mod testkit;
pub(crate) mod tui;
pub(crate) mod units;
