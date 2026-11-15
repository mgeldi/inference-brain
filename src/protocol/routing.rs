//! The routing view: the catalog knowledge the public inference port reads.
//!
//! The gateway (L3) never imports the supervisor (L4) or the catalog's owner, so what the daemon
//! knows of its models crosses the [`crate::inference_gateway::GatewayHost`] seam as this typed
//! value. One view describes one state of the daemon: the models a client may name, the names of
//! each, the slot facts of the launch that runs, and which model is loaded. `supervisor::views`
//! builds it from the published model list, the catalog's roles and the running plan; the gateway
//! keeps the last one it was published in a leaf cache and reads that cache on its async path.
//!
//! [`PublicModelRow`] is the allowlisted row the public port publishes: the keys a client has a
//! use for, and nothing else. A key that is not a field of this type cannot reach the public port,
//! which is the privacy rule: `local_path`, `file`, `backend_program`, `hint`,
//! `performance_history` and `model_ref` are not fields, and no code writes them here. The row is
//! **derived** from a [`RoutingModel`] ([`RoutingModel::public`]) and never written field by field,
//! which is what makes that rule structural rather than a filter. Its nineteen keys are the public
//! contract of `GET /v1/models`, of the document of one model (`GET /v1/models/{id}`) and
//! of the list beside a refused name: the id a client sends,
//! `object`, `created`, `owned_by`, the catalog key, the context (`context_window`, mirrored as
//! `context_length` and `meta.n_ctx` for the clients that read those names), the engine kind
//! (`engine`), whether the daemon runs the model (`loaded`), every alias, every role name, the
//! slot facts of the model's launch (`parallel_slots`, `slot_context`, `effective_slots`,
//! `slot_policy`), the derived ability `worker_pool`, which is the catalog's pool token **and** a
//! stated count of two slots or more (R-10), and the derived shape `slot_admission`, which says how
//! the port admits parallel streams to those slots — `pinned`, `count`, `emulated` for a pool whose
//! unequal slots the gateway's quota stands in for, or `unbounded` (R-9) — and `vision`, whether
//! the launch reads images (`true`, `false`, or `null` for an engine that decides by the model).
//!
//! The two types of the routed switch live here for the same reason: [`SwitchTarget`] is what a
//! request asks the host to do, [`SwitchAnswer`] is the host's answer before any client
//! mapping, and [`SwitchRefusal`] is the gateway's answer for a switch that did not happen —
//! shared by every request that joined the one attempt, by value, with the host's detail left
//! in the event log. The gateway (L3) may not import the supervisor (L4), so a switch
//! crosses the `GatewayHost` seam as these values and nothing else. **The mode a role asked for
//! rides the switch as one of them** (R-7): `SwitchTarget::mode` is the mode word of the role the
//! request named, and the host builds the launch of the model the role names *in* that mode.
//!
//! The view is a value: it holds no lock, and it is read as it stands. The gateway routes from it
//! (`crate::inference_gateway::routing`): a name in a request's `model` is resolved with
//! [`RoutingView::named`] to the row that owns it — a key, an alias, the id a server reports — and
//! with [`RoutingView::resolve`] to that row **or to the role of that row** the name names, which
//! is the row plus the mode the role asks for. A key, an alias and a role name belong to one row;
//! a served id that several rows share is a **family name**, answered by
//! [`RoutingView::served_family`] and routed by the table to the row that runs — and a family name
//! never reaches the role tier, because the catalog refuses a role named like the served id of a
//! row it does not name. The model a request with no name means is
//! [`RoutingView::loaded`] or, while none is, [`RoutingView::default`], and the rows of the view
//! are the list a refused name is answered with, the answer of `GET /v1/models`, and the document
//! of the one model a name of `GET /v1/models/{id}` resolves to — the same [`RoutingView::resolve`]
//! of the same name (`crate::inference_gateway::model_list`). A view with no rows is the
//! state of a gateway nobody has published to: it routes nothing, and its list is empty.
//!
//! The list shows **each served id once** (`listing`): a served id several rows share is the entry
//! of the row that runs, else of the row the routing table would send the id to
//! ([`RoutingView::listed`], [`RoutingView::family_answer`]); the other rows stay reachable under
//! their own keys. **Each role name is an entry of its own** as well, after the served ids: the
//! role's name as the `id`, with the facts of the row the role routes to, which is the row that
//! carries it ([`PublicModelRow::listed_as`]).

mod listing;

use crate::backend_kind::BackendKind;
use crate::protocol::gateway::GatewayCode;
use crate::units::Port;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;

/// The version of the very first publish. The empty view a gateway starts with has no version of
/// its own: nothing has been published, and any publish is newer than it.
pub(crate) const UNPUBLISHED: u64 = 0;

/// What the public port knows of one state of the daemon: the routable models, the names of each,
/// the slot facts of the launch that runs, and which model the daemon runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RoutingView {
    /// The publish's place in the daemon's one counter of them, which moves on every change of
    /// what this view describes: a catalog reload, a launch, a switch, a stop, an unexpected exit.
    /// A cache never takes a view of a lower version than the one it holds, which is what keeps a
    /// slow refresh from restoring knowledge of a state that is gone. `UNPUBLISHED` is the empty
    /// view, which describes no state.
    pub(crate) version: u64,
    /// The launch epoch this view was published under: `None` for the empty view a gateway
    /// starts with, which belongs to no launch and is therefore never current.
    pub(crate) epoch: Option<u64>,
    /// The key of the model the daemon runs, `None` while none does. The rows mark this one
    /// loaded.
    pub(crate) serving: Option<String>,
    /// The key of the catalog's default model, `None` when the catalog names one it cannot
    /// resolve.
    pub(crate) default: Option<String>,
    /// The whole seconds since the Unix epoch of the moment the daemon **loaded the catalog** this
    /// view is built from: stable across publishes of one catalog and moved only by a reload, which
    /// is what makes it the `created` of every row of the publish. The port stamps
    /// nothing of its own: a gateway nobody has published to has 0, the second of no catalog at all.
    pub(crate) created: u64,
    /// One row per routable model of the catalog, in the catalog's order.
    pub(crate) models: Vec<RoutingModel>,
}

impl RoutingView {
    /// The view of a gateway nobody has published to: no model, no launch it belongs to, and no
    /// version, so every publish is newer than it.
    pub(crate) fn empty() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Whether the view names no model, which is the state before the first publish: a gateway
    /// that has been published to knows the models its launch answers for.
    pub(crate) fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    /// Whether this view was published for the launch whose epoch is `epoch`. A view of an
    /// earlier launch is knowledge of a model that is gone: the reader refreshes it.
    pub(crate) fn is_current(&self, epoch: u64) -> bool {
        self.epoch == Some(epoch)
    }

    /// Whether nothing has ever been published into this view: the state of a gateway the daemon
    /// has told nothing to. It is not the empty list — a catalog with no models is a publish, and
    /// its rows are none — and it is the one state of the cache whose reader has nothing at all to
    /// answer with, which is why only that reader waits for the host
    /// (`crate::inference_gateway::routing::read_list_view`).
    pub(crate) fn never_published(&self) -> bool {
        self.version == UNPUBLISHED
    }

    /// The row of the model `key`, the catalog key being the name that never moves.
    pub(crate) fn row(&self, key: &str) -> Option<&RoutingModel> {
        self.models.iter().find(|model| model.key == key)
    }

    /// The model the daemon runs, as this view states it: the row of the key it names as serving,
    /// and `None` when the view names no model or names one it does not have a row for. A view
    /// with rows and no loaded model is the state of a model that is not loaded: the catalog is
    /// known, and what the port would wake is the daemon's to say.
    pub(crate) fn loaded(&self) -> Option<&RoutingModel> {
        self.serving
            .as_deref()
            .and_then(|key| self.row(key))
            .filter(|model| model.loaded)
    }

    /// The model a request naming `wanted` means, in the order the catalog resolves a name
    /// (`Config::resolve_model`): the exact key of a row first, then its aliases, then the id a
    /// server reports it under. Role names are not in this list: [`Self::resolve`] is the form
    /// that knows them.
    ///
    /// A key, an alias and a role name are names of one model: a name of those kinds that two
    /// rows claim is refused when the catalog is read, so at most one row owns such a name, and
    /// the order is what makes the answer of a valid catalog not depend on the row order. A
    /// **served id** is the exception: shared by several rows it is a family name,
    /// and this answers the member that aliases it — the family's preferred member
    /// ([`Self::preferred_member`]) — or, when no member aliases it, the first row
    /// that carries it; the routing table reads the family itself
    /// ([`Self::served_family`], `crate::inference_gateway::routing::decide`) and the models
    /// under one family id share every fact a forwarded request is answered from.
    pub(crate) fn named(&self, wanted: &str) -> Option<&RoutingModel> {
        self.owning(|model| model.key == wanted)
            .or_else(|| self.owning(|model| model.aliases.iter().any(|alias| alias == wanted)))
            .or_else(|| self.owning(|model| model.served_model_id == wanted))
    }

    /// The model a name in a request's `model` field resolves to: a catalog key, an alias, the
    /// id a server reports, or the name of a role, **in that order** (R-7). Role names are
    /// the last tier: a role is a name for a job, and a client that names a model by its key means
    /// that model. A key, an alias and a role name belong to one row, and a role named like
    /// another row's key, alias or served id is refused with them, so the tiers cannot disagree.
    /// A served id **shared** by several rows names a family, not a row: this answers the
    /// member the alias of the id names — the family's preferred member (
    /// [`Self::preferred_member`]) — or the first family row for the document of one name, and
    /// the routing table answers the family by the model that runs (
    /// [`Self::served_family`]).
    ///
    /// The answer carries the mode the role asked for — the only name of the view that asks for a
    /// mode — and the caller routes the switch with it ([`SwitchTarget::mode`]).
    pub(crate) fn resolve(&self, wanted: &str) -> Option<Resolved<'_>> {
        if let Some(model) = self.named(wanted) {
            return Some(Resolved { model, mode: None });
        }
        self.owning(|model| model.roles.iter().any(|role| role.name == wanted))
            .map(|model| Resolved {
                mode: model
                    .roles
                    .iter()
                    .find(|role| role.name == wanted)
                    .and_then(|role| role.mode.as_deref()),
                model,
            })
    }

    /// The first row `owns` answers true for, in the catalog's order.
    fn owning(&self, owns: impl Fn(&RoutingModel) -> bool) -> Option<&RoutingModel> {
        self.models.iter().find(|model| owns(model))
    }

    /// The rows that report under the served id `wanted`, in the catalog's order: **more than
    /// one** is a family, and `wanted` is then a family name. A name with a family
    /// behind it reaches the port on the served tier, and on the alias tier when one row of
    /// the family aliases it — the routing table of
    /// `crate::inference_gateway::routing` answers it by the model that runs, by the
    /// family's preferred member ([`Self::preferred_member`]) when a stranger runs, by the
    /// catalog's default when that model is of the family and no member aliases the id, and
    /// by nothing else.
    pub(crate) fn served_family(&self, wanted: &str) -> Vec<&RoutingModel> {
        self.models
            .iter()
            .filter(|model| model.served_model_id == wanted)
            .collect()
    }

    /// The member of the family behind the shared id `wanted` that the id **names**:
    /// the row that reports under the id and carries it as one of its aliases —
    /// the alias of the shared id names the family's preferred member. The catalog refuses a
    /// second such row, so the answer of a valid catalog does not depend on the row order, and
    /// `None` when no row of the family aliases the id.
    pub(crate) fn preferred_member(&self, wanted: &str) -> Option<&RoutingModel> {
        self.owning(|model| {
            model.served_model_id == wanted && model.aliases.iter().any(|alias| alias == wanted)
        })
    }
}

/// What a name in a request's `model` resolved to: the row that owns the name, and the runtime
/// mode the role it named asks that model to run in. A key, an alias and a served id name no mode,
/// and only a role's name can ask for one (R-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Resolved<'a> {
    /// The row the name belongs to.
    pub(crate) model: &'a RoutingModel,
    /// The mode the role asked for, `None` for every other name: a plain key asks for no mode,
    /// and the mode of the launch that runs is the mode that serves it.
    pub(crate) mode: Option<&'a str>,
}

/// One role of a model, as the port knows it: the name a client may write in `model`, and the
/// runtime mode the role asks for. `config` reads the pair from `[roles]` as one value, and the
/// user catalog's role replaces the shared one of the same name as a whole, so this is the whole
/// of what a name asks for. The name is a public word — the list of the port names it beside the
/// model it routes to — and the mode is a word of the catalog's mode table, never a path, a
/// program or a hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelRole {
    /// The role's name.
    pub(crate) name: String,
    /// The mode the role asks for, `None` when the role names its model alone.
    pub(crate) mode: Option<String>,
}

impl ModelRole {
    /// A role that names its model and asks for no mode.
    pub(crate) fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            mode: None,
        }
    }

    /// A role that names its model and the mode it asks it to run in.
    pub(crate) fn asking(name: &str, mode: &str) -> Self {
        Self {
            name: name.to_owned(),
            mode: Some(mode.to_owned()),
        }
    }
}

/// One routable model, as the public port knows it: its names, the slot facts of the launch it
/// gets, and the markers of the state the view was published in. The public row is derived from
/// these, so the port publishes nothing that is not stated here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RoutingModel {
    /// The catalog key.
    pub(crate) key: String,
    /// Every alias of the row, in the catalog's spelling and order, the way `config` reads them.
    pub(crate) aliases: Vec<String>,
    /// The id the server reports this model under, and the id a client sends for it: the
    /// catalog's `served_model_id`, else the first alias, else the key.
    pub(crate) served_model_id: String,
    /// The roles of this model (`[roles]` of the catalog), in name order: the names a client may
    /// write in `model` for this row, and the mode each asks it to run in. The public row names
    /// the **names**, which is what a client sends; the mode is the second fact, read by the
    /// routing and never published (R-2).
    pub(crate) roles: Vec<ModelRole>,
    /// The runtime-mode names this model's launch can apply: its profile's table, when its
    /// backend applies a mode by restarting, and empty for a model with no mode at all. **Private
    /// to the view**: it is the fact the port checks a role's mode against (R-7), and no key, no
    /// value and no word of a public row.
    pub(crate) modes: Vec<String>,
    /// The mode the launch that runs this model is in, `None` when the launch runs no mode of its
    /// own or this model does not run. The port compares a role's mode with it: the row that runs
    /// in the mode the role asks is forwarded, and the row that runs in another is the switch that
    /// carries it (R-7). With the key it is the **pair** the endpoint answers for: the
    /// same number the hibernation gate remembers of its launch, and the mode a wake of a model
    /// that slept in one comes back in.
    pub(crate) mode: Option<String>,
    /// The context the catalog states for the model, the `context_window` of the public row.
    pub(crate) context_window: u32,
    /// The engine kind the model's launch runs on: the catalog's `backend_kind`, and the `engine`
    /// of the public row (`BackendKind::as_str`, `llama-cpp`, `strata`, `ninfer`, ...). A
    /// polystrata row keeps its own word: it is its own kind, behind Strata's HTTP server.
    pub(crate) engine: BackendKind,
    /// Requests the launch runs at once, as its arguments state them; `None` when it states no
    /// positive count and the server picks its own. Of the running launch for the model that
    /// serves, of the default preset for every other model, exactly as `/models` states them.
    pub(crate) parallel_slots: Option<u32>,
    /// Tokens one slot can count on; `None` when it cannot be derived, which is whenever
    /// `parallel_slots` is.
    pub(crate) slot_context: Option<u32>,
    /// What the launch runs at once: the count the launch states, else the engine's default;
    /// `None` when the engine does not say. Of the running launch for the loaded model.
    pub(crate) effective_slots: Option<u32>,
    /// How the context is shared between those slots, in the words `/models` publishes; `None`
    /// when the engine does not divide its context.
    pub(crate) slot_policy: Option<String>,
    /// Whether a request can be sent to one chosen slot of this launch.
    pub(crate) pin: bool,
    /// Whether the catalog entry carries the catalog's pool token — `preferred_roles` naming
    /// `model_slots::WORKER_POOL_ROLE`, spelled `swarm` in the catalog. It is **private to the
    /// view**: one of the two facts the public `worker_pool` is derived from, never a key, a value
    /// or a word of a public row (R-10).
    pub(crate) worker_pool_tag: bool,
    /// Whether this is the model the daemon runs.
    pub(crate) loaded: bool,
    /// Whether the launch of this model reads images, as `/models` states it for the row
    /// (`ModelRowDto::vision`): the `vision` of the public row. The running launch's word for the
    /// model that runs, the default preset's for every other. `None` is "the engine decides by
    /// the model, not known here".
    pub(crate) vision: Option<bool>,
    /// Whether this is the catalog's default model.
    pub(crate) is_default: bool,
}

impl RoutingModel {
    /// The row the public port publishes for this model: its names, its launch's slot facts, the
    /// derived ability, and the catalog's load second `created` the view carries, and nothing else.
    pub(crate) fn public(&self, created: u64) -> PublicModelRow {
        PublicModelRow::of(self, created)
    }

    /// The ability behind the row's `worker_pool` (R-10): this launch is a **pool**
    /// the catalog says so, and it runs several requests at once. Both facts, never one: the
    /// catalog's pool token (`worker_pool_tag`, spelled `swarm` in the catalog, which keeps that
    /// spelling there and is never a key, a value or a word of a public row), **and** a stated slot
    /// count of two or more. A launch that states no count claims nothing, whatever the engine's
    /// own default is — a llama.cpp row without `-np` is an ordinary model of one server that
    /// happens to run four slots by default, and a harness that selects pools by this key must not
    /// be pointed at it. A row tagged as a pool that runs one slot claims nothing either: the
    /// `doctor` rules a pool entry is held to are the same two facts read as rules.
    pub(crate) fn is_worker_pool(&self) -> bool {
        self.worker_pool_tag && self.effective_slots.is_some_and(|slots| slots >= 2)
    }

    /// How the gateway's slot ledger admits to this launch (R-9), derived from the
    /// same facts the row publishes and nothing else: a pool is the gateway's **emulated** quota,
    /// because its slots are not equal; a launch that can be told which slot to take (`pin: true`,
    /// the declaration of `capabilities.rs`) **and states** two slots or more is **pinned**, and
    /// the port names a slot in the request's body; every other launch with a count to name is
    /// admitted by **count**, and its bodies are never rewritten; and a launch that names no count
    /// at all is **unbounded**, because the port has no number to hold a request behind.
    ///
    /// The count that pins is the one the launch **states** (`parallel_slots`), never
    /// `effective_slots`, which is the engine's own default when nothing is stated: a llama.cpp row
    /// without `-np` runs four slots the engine picked, its conversation cache is live on them, and
    /// a slot number the port wrote into such a request is the archive's own refusal
    /// (`SlotNotZero`, `docs/hibernation.md`). A stated count of one is the same: the launch has
    /// one place, the port has nothing to choose, and rewriting its body for `id_slot: 0` buys
    /// nothing. Both are `Count`: capacity is the count the launch runs, the engine places its own
    /// requests, and no byte of the body moves.
    pub(crate) fn slot_admission(&self) -> SlotAdmission {
        if self.is_worker_pool() {
            return SlotAdmission::Emulated;
        }
        if self.effective_slots.is_none_or(|slots| slots == 0) {
            return SlotAdmission::Unbounded;
        }
        match (self.pin, self.parallel_slots) {
            (true, Some(slots)) if slots >= 2 => SlotAdmission::Pinned,
            _ => SlotAdmission::Count,
        }
    }

    /// The role names of this row, in the catalog's name order: the `roles` of the public row, and
    /// the names [`RoutingView::resolve`] answers a request by. The words of a role's mode are not
    /// among them — the port publishes the names a client sends, and reads the mode itself.
    pub(crate) fn role_names(&self) -> Vec<&str> {
        self.roles.iter().map(|role| role.name.as_str()).collect()
    }

    /// Whether this model's launch can be started in the mode `mode`: the name is in the table of
    /// its profile, which is empty for a row whose backend applies no mode (R-7). Asked the way
    /// `POST /mode` asks it, on the facts the view carries.
    pub(crate) fn applies_mode(&self, mode: &str) -> bool {
        self.modes.iter().any(|name| name == mode)
    }

    /// Whether the launch that runs this model is in the mode `mode`.
    pub(crate) fn runs_mode(&self, mode: &str) -> bool {
        self.mode.as_deref() == Some(mode)
    }
}

/// How the port admits to the slots of one launch (R-9): the shape the row's own
/// facts derive, and the word the public row states. The gateway's ledger is the reader
/// (`inference_gateway::slots`); this type is the fact it reads, and the fact a client sees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SlotAdmission {
    /// The launch can be told which slot takes a request (`pin: true`) **and states** two slots or
    /// more: the ledger hands out slot numbers, and writes `id_slot` into the body of a request
    /// that named none. A request that names a slot a live stream holds queues behind it.
    Pinned,
    /// A count to admit by, on an engine that places its own requests — a launch that states one
    /// slot, and a launch whose count is the engine's default. Admitted by number, and
    /// the request's body is never rewritten.
    Count,
    /// A pooled launch, whose slots are not equal: the gateway's named quota stands in for them,
    /// and says so (**emulated**) in this row and in the event log.
    Emulated,
    /// The launch names no slot count at all: the port names no capacity and admits every request.
    #[default]
    Unbounded,
}

impl SlotAdmission {
    /// The word the public row states.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Count => "count",
            Self::Emulated => "emulated",
            Self::Unbounded => "unbounded",
        }
    }
}

/// The `owned_by` of every row: the product, never the engine. The engine kind is the row's own
/// `engine`, and the one word of `owned_by` stays the same across a catalog edit, an engine
/// change and a release, so a client that keys on it keeps working.
const OWNED_BY: &str = "inference-brain";

/// The `meta` object of a public row, the llama.cpp-style place for the facts of the model. Only
/// the context is stated: the port knows no vocabulary size, parameter count or file size that it
/// may publish (`size` would name an artifact).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct PublicModelMeta {
    /// The context in tokens: [`PublicModelRow::context_length`].
    pub n_ctx: u32,
}

/// The allowlisted row of the public model list: the keys a client has a use for, and no key
/// that names a file, a program, a path, a hint, a history or a remote reference. Serialized in
/// this field order. It is written, never read back: a test that reads a public row reads JSON,
/// and the row's own keys are the contract.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct PublicModelRow {
    /// The id a client sends: [`RoutingModel::served_model_id`].
    pub id: String,
    /// Always `model`, the OpenAI spelling of a list entry.
    pub object: String,
    /// Whole seconds since the Unix epoch of the moment the daemon loaded the catalog this row
    /// comes from ([`RoutingView::created`]): the OpenAI model object's `created`, the
    /// same number in every row of one publish, and a number that names no file, path or machine.
    pub created: u64,
    /// The owner of the served model, as the gateway's list has always said.
    pub owned_by: String,
    /// The catalog key, so a client can name the model it means without the artifact.
    pub model_key: String,
    /// The context the catalog states for the model.
    pub context_window: u32,
    /// The same number as `context_window`, under the name OpenAI-compatible clients read the
    /// context of a model by. It is the context the model's launch is asked for: the catalog's
    /// `context` (a preset's or a request's own `-c` is not reflected, see `docs/control-api.md`).
    pub context_length: u32,
    /// The same number again, the way llama.cpp-style clients read it (`meta.n_ctx`).
    pub meta: PublicModelMeta,
    /// The engine kind the model runs on: the catalog's `backend_kind` word (`llama-cpp`,
    /// `strata`, `ninfer`, ...), so a client knows what it talks to without the program or a path.
    pub engine: String,
    /// Whether this is the model the daemon runs: the row of the launch that is up. At most one
    /// row of a list is loaded, and none while nothing runs (stopped, asleep, or unloaded). It is
    /// as new as the publish the list was read from: after a switch the list shows the newer
    /// publish, and a read in the same instant may still show the older one.
    pub loaded: bool,
    /// Every alias of the model, in the catalog's order: a name the port routes by, so a client
    /// that reads the list has the names it may send.
    pub aliases: Vec<String>,
    /// The role names that resolve to this model: a name a client may write in `model`, and the
    /// name of the model this port routes such a request to. The role's mode is not published: it
    /// is a fact of the catalog's mode table, read by the routing (R-7) and no key of this row.
    pub roles: Vec<String>,
    /// Requests the launch runs at once, as its arguments state them; `null` when it states none.
    pub parallel_slots: Option<u32>,
    /// Tokens one slot can count on; `null` when it cannot be derived.
    pub slot_context: Option<u32>,
    /// Requests the server will run at once; `null` when the engine has no count to name.
    pub effective_slots: Option<u32>,
    /// How the context is shared between those slots: `split_evenly`, `shared_pool` or
    /// `replicated`; `null` for an engine that does not divide its context.
    pub slot_policy: Option<String>,
    /// Whether this launch is a worker pool: the catalog's pool token **and** a stated slot count
    /// of two or more, derived from the facts above ([`RoutingModel::is_worker_pool`], R-10). The
    /// catalog's word for such a row is the `swarm` token, which stays in the catalog: it is no
    /// key, no value and no word of this port's answer.
    pub worker_pool: bool,
    /// How this port admits parallel streams to the launch's slots, derived from the facts above
    /// ([`RoutingModel::slot_admission`], R-9): `pinned`, when the port numbers the slots
    /// and writes `id_slot` into a request that named none; `count`, for an engine that places its
    /// own requests and is admitted by number with its bodies left alone; `emulated`, for a pooled
    /// launch whose unequal slots the gateway's own quota stands in for; and `unbounded`
    /// for a launch that states no count, where the port names no capacity at all. The number
    /// behind the word is `effective_slots`, capped by the gateway's quota for a pool.
    pub slot_admission: String,
    /// Whether the model's launch reads images: `true` for a launch that loads a reader, `false`
    /// for one that does not (it cannot read an image sent to it), `null` when the engine decides
    /// by the model whether it does and the port does not know.
    pub vision: Option<bool>,
}

impl PublicModelRow {
    /// The row of `model`, derived from the facts it states and the `created` of the view it came
    /// from: the names a client sends, the slot facts of its launch, the one ability those facts
    /// derive, and the second the catalog was loaded. No caller writes a key of its own into a
    /// public row, which is what keeps the six private keys off this surface.
    pub(crate) fn of(model: &RoutingModel, created: u64) -> Self {
        Self::listed_as(model, &model.served_model_id, created)
    }

    /// The row of `model` listed under `id`: every fact is the model's own, and only the id is the
    /// name a client sends. A served id is [`Self::of`]; a role name is the entry the list shows
    /// for the role (`listing`), which states the context, `loaded` and `engine` of the row the
    /// role routes to.
    pub(crate) fn listed_as(model: &RoutingModel, id: &str, created: u64) -> Self {
        Self {
            id: id.to_owned(),
            object: "model".to_owned(),
            created,
            owned_by: OWNED_BY.to_owned(),
            model_key: model.key.clone(),
            context_window: model.context_window,
            context_length: model.context_window,
            meta: PublicModelMeta {
                n_ctx: model.context_window,
            },
            engine: model.engine.as_str().to_owned(),
            loaded: model.loaded,
            aliases: model.aliases.clone(),
            roles: model.role_names().into_iter().map(str::to_owned).collect(),
            parallel_slots: model.parallel_slots,
            slot_context: model.slot_context,
            effective_slots: model.effective_slots,
            slot_policy: model.slot_policy.clone(),
            worker_pool: model.is_worker_pool(),
            slot_admission: model.slot_admission().as_str().to_owned(),
            vision: model.vision,
        }
    }
}

/// What a routed request asks the host to do. The key is the catalog key the request's name
/// resolved to — never the client's own text — and `public` is the endpoint the switch fences.
/// `mode` is the runtime mode the request's **role** asked for: the host starts the named model
/// with that mode's arguments, and a mode the row cannot apply is the refusal of the request
/// (R-7). The mode rides the lifecycle **ask** from its first step, so the install of the launch,
/// the routing view it publishes, the hibernation target and the wake that restores it name the
/// pair the request asked for. `overridden` is the whole of what a client may say about the preflight: on the public
/// port it is always `false` (the header is ignored until the token gains scopes), and
/// only the control socket's `--override` sets it. `lock_budget` is the most the host may wait
/// for the lifecycle lock: the gateway passes what is left of its `switch_wait`, so a long
/// control operation cannot make the switch's bound unbounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SwitchTarget {
    pub public: Port,
    pub model_key: String,
    /// The mode the role named asked for, `None` for a key, an alias and a served id, which ask
    /// for no mode of their own.
    pub mode: Option<String>,
    pub overridden: bool,
    pub lock_budget: Duration,
}

/// The host's answer to a switch, before any client mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwitchAnswer {
    /// The fence stands, the endpoint is quiet, and the named model is coming up: a lifecycle
    /// fact of this request, and the gateway records `gateway_switched`.
    Switched,
    /// The port already answers for the named model — another request made this switch. The
    /// gateway proceeds to its ticket and records no `gateway_switched` event: a switch that was
    /// not made is not a lifecycle fact of this request.
    Served,
    /// The endpoint is not quiet under its fence, a lifecycle step is mid-flight, the fence was
    /// lost, or the lifecycle lock outlived its budget: the gateway asks again, inside
    /// `limits.switch_wait`, and answers 503 `model_switching` past that bound.
    Waiting,
}

/// The gateway's answer for a routed switch that did not happen, shared by every request that
/// joined the one attempt: the status, the word and the generic sentence a client reads. The
/// host's own detail never enters it: the cause goes to the event log, and
/// what crosses the seam by value is the whole of what a waiter reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SwitchRefusal {
    pub status: u16,
    pub code: GatewayCode,
    pub message: String,
    /// The `Retry-After` the refusal named when it was decided — the seconds left of a dwell, a
    /// backoff or the per-minute cap — carried so every waiter of the attempt reads the same hint.
    /// `None` where the code's own rule names the wait, or no wait helps.
    pub retry_after: Option<u32>,
}
