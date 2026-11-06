//! The published snapshot: every document a read route serves, in one typed value that one
//! publish fills.
//!
//! [`PublishedSnapshot`] holds the supervisor's parts (its `control_snapshot` builds them under
//! the lifecycle lock) beside the three the plane owns (`gpu`, `host`, `context_probe`) and the
//! three counters of a sample. A publish writes it once; a route serializes the one part it
//! serves, and no part is written back into a string to be read again.
//!
//! Two routes assemble their body from the parts at read time, and only they do: `/status` is the
//! published status with `configuration`, `transition` and `degraded` attached to it, and
//! `/dashboard` the fields of [`DASHBOARD_FIELDS`] with the same three inside its `status` and
//! the first two of them at its top. Every other route serves one part. The `configuration` a read
//! attaches names the files the running catalog came from ([`configuration_dto`], T-09D), absolute
//! as the daemon resolved them; the copy out of the plane's lock ([`CatalogState::capture`]) and the
//! resolution are kept apart, because resolving a relative path reads the working directory and no
//! lock is held across filesystem access (style rule 2).
//!
//! `telemetry` and `events` are documents and stay documents here, for a reason of their own:
//!
//! - `telemetry` is written by three parties over its life — the supervisor, this plane and the
//!   observer — each merging the keys of its own type into what the previous one left
//!   (`protocol::telemetry`). Which party writes a key first decides where that key stands in
//!   the document, and the ledger of a launch's energy removes the keys a new set of windows has
//!   not got: one fixed field order cannot keep those bytes.
//! - `events` is the event log's own document, whose type borrows the text of the log
//!   (`telemetry::wire`), so what outlives the call is the document.
//!
//! `gpu` is the collector's `GpuDto`, kept typed: the observer hands over what the collector
//! built, the routes serialize it where they serve it, and the three readers of a board sample
//! (the progress of a load, one point of the telemetry ring, the launch's energy) ask the DTO.
//!
//! Lock order: the Supervisor mutex, then this value (the observer writes it under the
//! Supervisor lock). The `/status` and `/dashboard` read takes `configuration` and `transition`
//! first and only then reads this value; nothing that holds this value for writing takes those,
//! so the read cannot wait behind a publish it is waiting for.

use super::energy::RateLedger;
use super::model_fit::FitLedger;
use super::{Configuration, ConfigurationDto, DegradedDto, LoadProgressDto};
use crate::protocol::context_probe::ContextProbeStatusDto;
use crate::protocol::energy::EnergyDto;
use crate::protocol::gateway::GatewayDto;
use crate::protocol::gpu::GpuDto;
use crate::protocol::host::HostDto;
use crate::protocol::models::ModelsDto;
use crate::protocol::role_usage::RoleUsageDto;
use crate::protocol::runtime::RuntimeDto;
use crate::protocol::stats::StatsDto;
use crate::protocol::status::{StatusDto, TransitionDto};
use crate::protocol::{to_json, to_value};
use crate::supervisor::ControlSnapshot;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[cfg(all(test, unix))]
mod catalog_path_tests;

/// The fields of the snapshot that the `/status` and `/dashboard` bodies carry, in the order of
/// the body. `stats` is not one of them: the dashboard's owner reads the statistics from
/// `/stats`. `fit_machine` is the card the model list's verdicts were judged against (T-09G2): it
/// stands beside `gpu`, outside the list a client may hold back with `?models_rev=`, so a client
/// that holds the list reads the card of every poll, not the card of the poll that last changed
/// the list.
pub(super) const DASHBOARD_FIELDS: [&str; 14] = [
    "status",
    "models",
    "models_revision",
    "runtime",
    "events",
    "telemetry",
    "gpu",
    "fit_machine",
    "host",
    "energy",
    "context_probe",
    "generation",
    "revision",
    "sampled_at_ms",
];

/// What `ControlPlane::published` keeps: the last sample of the whole daemon.
pub(super) struct PublishedSnapshot {
    pub(super) status: StatusDto,
    pub(super) models: ModelsDto,
    /// The cache's revision of the model list: it moves when the cache's bytes do, which hold no
    /// verdict. What a client is served is [`Self::served_models_revision`].
    pub(super) models_revision: u64,
    /// What the verdicts of the list said at each pass, so that a changed verdict moves the
    /// revision the dashboard serves (`model_fit`).
    pub(super) fit_ledger: FitLedger,
    /// The same for the rates of the rows, which a price change moves (`control_plane::energy`).
    pub(super) rate_ledger: RateLedger,
    pub(super) runtime: RuntimeDto,
    pub(super) stats: StatsDto,
    /// The event log as it stood, in its own document.
    pub(super) events: Value,
    /// The session's snapshot, with the keys the publisher, the observer and the ledger of the
    /// launch add; see the module header.
    pub(super) telemetry: Value,
    /// The board as the observer's collector last sampled it; [`GpuDto::pending`] until one has.
    pub(super) gpu: GpuDto,
    pub(super) host: HostDto,
    /// What the energy ledger says of itself: the tariff in force, the sensors, whether it can
    /// keep what it records. The plane writes it at every publish and at a tariff change.
    pub(super) energy: EnergyDto,
    pub(super) context_probe: ContextProbeStatusDto,
    /// The public inference port as the gateway last stood, the body of `GET /gateway`
    /// (`protocol::gateway::GatewayDto`). The supervisor fills it from the gateway's leaf at
    /// every publish; a daemon with no gateway publishes the idle one. No token, ever.
    pub(super) gateway: GatewayDto,
    /// What the port counted of the current local day — the requests of every name it routed
    /// and the routed switches — the body of `GET /gateway/usage`
    /// (`protocol::role_usage::RoleUsageDto`, T-09L). The supervisor fills it from the
    /// gateway's leaf at every publish, and nothing is persisted: a restart starts the day
    /// again, which is what the document's own `since_start` keys tell a reader apart from a
    /// quiet day.
    pub(super) role_usage: RoleUsageDto,
    /// The launch the `telemetry` describes, copied out of it so that a client sees one launch
    /// across a refresh.
    pub(super) generation: Option<u64>,
    pub(super) revision: u64,
    pub(super) sampled_at_ms: u64,
}

impl PublishedSnapshot {
    /// The snapshot of a plane that has not published yet: every part at its own default.
    /// `ControlPlane::start` publishes before it serves a read, so only a test reads this one.
    pub(super) fn empty() -> Self {
        Self {
            status: StatusDto::default(),
            gateway: GatewayDto::default(),
            role_usage: RoleUsageDto::default(),
            models: ModelsDto::default(),
            models_revision: 0,
            fit_ledger: FitLedger::default(),
            rate_ledger: RateLedger::default(),
            runtime: RuntimeDto::stopped(),
            stats: StatsDto::empty(),
            events: Value::Array(Vec::new()),
            telemetry: Value::Null,
            gpu: GpuDto::pending(),
            host: HostDto::default(),
            energy: EnergyDto::default(),
            context_probe: ContextProbeStatusDto::default(),
            generation: None,
            revision: 0,
            sampled_at_ms: 0,
        }
    }

    /// A snapshot of one publish, with nothing of the plane's own yet. A test that drives the
    /// observer without a worker builds the state one publication would have left.
    #[cfg(all(test, unix))]
    pub(super) fn from_parts(parts: ControlSnapshot) -> Self {
        let mut snapshot = Self::empty();
        snapshot.fill(parts);
        snapshot
    }

    /// The supervisor's documents of one step, in the place each has in the snapshot. What the
    /// plane owns (`gpu`, `host`, `context_probe`) and the counters of the sample keep theirs.
    pub(super) fn fill(&mut self, parts: ControlSnapshot) {
        self.gateway = parts.gateway;
        self.role_usage = parts.role_usage;
        self.status = parts.status;
        self.models = parts.models;
        self.models_revision = parts.models_revision;
        self.runtime = parts.runtime;
        self.stats = parts.stats;
        self.events = parts.events;
        self.telemetry = parts.telemetry;
    }

    /// The revision of the model list a client holds and names back in `?models_rev=`: the cache's,
    /// plus the passes that changed a verdict or a rate. Each only grows, and each grows exactly when its
    /// part of the served bytes changes, so the sum moves exactly when the list does and a client
    /// that names it back is told `unchanged` only for the list it holds.
    pub(super) fn served_models_revision(&self) -> u64 {
        self.models_revision
            .saturating_add(self.fit_ledger.generation())
            .saturating_add(self.rate_ledger.generation())
    }

    /// The launch the snapshot describes.
    pub(super) fn lifecycle_generation(&self) -> Option<u64> {
        lifecycle_generation(&self.telemetry)
    }

    /// The millijoules the board has used, from the sample the snapshot last published. `None`
    /// for a sample that is not a board, and for a board with no running counter.
    pub(super) fn gpu_energy_mj(&self) -> Option<u64> {
        self.gpu.energy_mj()
    }

    /// The progress of a load in the published document, if a model is loading.
    pub(super) fn load_progress(&self) -> Option<LoadProgressDto> {
        self.status
            .startup
            .as_ref()
            .and_then(|startup| startup.progress.clone())
    }

    /// Attaches the load progress to the startup of the status, which is where it stands while a
    /// model loads.
    pub(super) fn set_load_progress(&mut self, progress: Option<LoadProgressDto>) {
        if let Some(startup) = self.status.startup.as_mut() {
            startup.progress = progress;
        }
    }

    /// The body of the read-only route that serves `field` as it is; `None` for a field of the
    /// snapshot that no route serves alone.
    pub(super) fn body(&self, field: &str) -> Option<String> {
        Some(match field {
            "models" => to_json(&self.models),
            "runtime" => to_json(&self.runtime),
            "events" => self.events.to_string(),
            "stats" => to_json(&self.stats),
            "telemetry" => self.telemetry.to_string(),
            "gpu" => to_json(&self.gpu),
            "host" => to_json(&self.host),
            "energy" => to_json(&self.energy),
            "context_probe" => to_json(&self.context_probe),
            "role_usage" => to_json(&self.role_usage),
            _ => return None,
        })
    }

    /// The one part of the snapshot that `field` names, as a document, for the dashboard.
    fn part(&self, field: &str, models_unchanged: bool) -> Option<Value> {
        Some(match field {
            "status" => to_value(&self.status),
            "models" if models_unchanged => json!({"unchanged": true}),
            "models" => to_value(&self.models),
            "models_revision" => json!(self.served_models_revision()),
            "runtime" => to_value(&self.runtime),
            "events" => self.events.clone(),
            "telemetry" => self.telemetry.clone(),
            "gpu" => to_value(&self.gpu),
            "fit_machine" => to_value(&self.models.fit_machine),
            "host" => to_value(&self.host),
            "energy" => to_value(&self.energy),
            "context_probe" => to_value(&self.context_probe),
            "generation" => json!(self.generation),
            "revision" => json!(self.revision),
            "sampled_at_ms" => json!(self.sampled_at_ms),
            _ => return None,
        })
    }
}

/// The launch a `telemetry` document describes: the one number every route agrees is this
/// launch's, written by the supervisor into the session's snapshot.
pub(super) fn lifecycle_generation(telemetry: &Value) -> Option<u64> {
    telemetry
        .get("lifecycle_generation")
        .and_then(Value::as_u64)
}

/// The fields of `published` a `/status` or `/dashboard` read serves. A client that already
/// holds the model list (the revision it names in the query is the current one) gets
/// `{"unchanged": true}` for it, which is the contract of the `models` key of the TUI dashboard.
pub(super) fn select_dashboard_fields(
    published: &PublishedSnapshot,
    path: &str,
    query: &str,
) -> Value {
    let fields: &[&str] = if path == "/status" {
        &["status"]
    } else {
        &DASHBOARD_FIELDS
    };
    let models_unchanged = path == "/dashboard"
        && held_models_revision(query)
            .is_some_and(|held| published.served_models_revision() == held);
    Value::Object(
        fields
            .iter()
            .filter_map(|field| {
                published
                    .part(field, models_unchanged)
                    .map(|part| ((*field).to_owned(), part))
            })
            .collect(),
    )
}

/// The model-list revision the dashboard client holds, from `?models_rev=<n>`.
pub(super) fn held_models_revision(query: &str) -> Option<u64> {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("models_rev=")?.parse::<u64>().ok())
}

/// The `/status` document: the status of the model, with the three parts a read adds to it — the
/// configuration the daemon runs on, the transition in flight, and the health of the worker. The
/// status type writes `configuration`, `transition` and `degraded` last, and writes `degraded`
/// always, so `to_value` of the status has the three keys and this fills in their values:
/// `degraded` is `null` while the worker is healthy, as `/status` has always carried it.
pub(super) fn status_document(
    status: &StatusDto,
    configuration: ConfigurationDto,
    transition: &TransitionDto,
    degraded: &Option<DegradedDto>,
) -> Value {
    let mut status = status.clone();
    status.configuration = Some(configuration);
    status.transition = Some(transition.clone());
    let mut document = to_value(&status);
    document["degraded"] = to_value(degraded);
    document
}

/// The `/dashboard` document: the fields of `DASHBOARD_FIELDS`, then the configuration and the
/// transition a read adds at the top of it, where the dashboard's owner reads them. Its `status`
/// part is the whole `/status` document, keys included.
pub(super) fn dashboard_document(
    published: &PublishedSnapshot,
    query: &str,
    configuration: &ConfigurationDto,
    transition: &TransitionDto,
    degraded: &Option<DegradedDto>,
) -> Value {
    let mut document = select_dashboard_fields(published, "/dashboard", query);
    if let Some(fields) = document.as_object_mut() {
        // The same three parts `/status` carries, in the status the dashboard holds.
        if let Some(status) = fields.get_mut("status").and_then(Value::as_object_mut) {
            status.insert("configuration".into(), to_value(configuration));
            status.insert("transition".into(), to_value(transition));
            status.insert("degraded".into(), to_value(degraded));
        }
        fields.insert("configuration".into(), to_value(configuration));
        fields.insert("transition".into(), to_value(transition));
    }
    document
}

/// The keys of the `configuration` object that name a file, in the order the type declares them.
/// `snapshot::catalog_path_tests` loops over them; the privacy tests of the public port name the
/// same keys where they check a row's keys. No production code reads them, since the DTO writes
/// each field by its own name.
#[cfg(all(test, unix))]
pub(super) const PATH_KEYS: [&str; 3] = ["catalog_path", "local_config_path", "user_catalog_path"];

/// The `configuration` of one read, copied out of the plane's lock: the generation, the last reload
/// error and whether an edit waits, beside the three files the running catalog was layered from.
pub(super) struct CatalogState {
    generation: u64,
    error: Option<String>,
    pending: bool,
    catalog: Option<PathBuf>,
    overlay: PathBuf,
    user: Option<PathBuf>,
}

impl CatalogState {
    /// A copy of what the plane keeps, so the read serializes with no lock held.
    pub(super) fn capture(configuration: &Configuration) -> Self {
        Self {
            generation: configuration.generation,
            error: configuration.error.clone(),
            pending: configuration.pending.is_some(),
            catalog: configuration.path.clone(),
            overlay: configuration.local_path.clone(),
            user: configuration.user_path.clone(),
        }
    }
}

/// The `configuration` object a `/status` or `/dashboard` read carries, with the path of every file
/// the running catalog came from absolute as the daemon resolved it (T-09D): an app that attached to
/// a daemon it did not start edits **that** catalog (O-064), and the public inference port is told
/// nothing of these files — they are no field of `protocol::routing::PublicModelRow`, whose row is
/// derived from the routing view and never written key by key, so no path can ride it. A file the
/// daemon has none of is `null`.
pub(super) fn configuration_dto(state: &CatalogState) -> ConfigurationDto {
    ConfigurationDto {
        generation: state.generation,
        last_error: state.error.clone(),
        pending: state.pending,
        catalog_path: published(state.catalog.as_deref()),
        local_config_path: published(Some(state.overlay.as_path())),
        user_catalog_path: published(state.user.as_deref()),
    }
}

/// One path as the daemon resolved it, in the text a client reads: `None` for a path the daemon has
/// none of, which is what an unset machine overlay is (`Config::local_config_path` is an empty path
/// when the catalog came from no file). Where there is no working directory to resolve against, the
/// path is published as the daemon was handed it.
fn published(path: Option<&Path>) -> Option<String> {
    let path = path.filter(|path| !path.as_os_str().is_empty())?;
    let resolved = crate::host_config::absolute_path(path).unwrap_or_else(|_| path.to_path_buf());
    Some(resolved.display().to_string())
}
