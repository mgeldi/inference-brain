# Architecture

How Inference Brain is put together: the modules and the rule that orders them,
which process owns which, how a model switch runs, the state machines behind the
status document, the threads and locks, and the policies for errors and `unsafe`
code. The decisions behind the structure are in the [decision
records](#decision-records). Running the product is in [operation.md](operation.md),
the wire contract in [control-api.md](control-api.md), the build and the gate in
[development.md](development.md), and the binding code rules in the
[style guide](development/style.md).

Inference Brain supervises one local model server at a time on one GPU. A daemon
owns the server process. A control socket carries commands and reads. A loopback
gateway fronts the server's inference port so that a client keeps one address
across switches. The desktop app, the tray app, the terminal UI
and the command line are front ends over the daemon: the desktop app speaks to the
library's `desktop` module, the others talk to the control socket.

The notification-area menus set the daemon's model loading pause through the control socket.
The hibernation gate checks it before a request can claim a wake or a switch fence, and the
supervisor checks it under the lifecycle lock before a model launch.

## The idea in five minutes

Start here if you want to contribute. The rest of this document is the detail.

Inference Brain is an inference manager. You register models once, each on the
engine that serves it best (llama.cpp, vLLM, NInfer, FreeToken, Strata,
PolyStrata or Edge0), and start, stop and switch them from one place. Clients talk to one
local endpoint, the gateway, and name the model they want in each request. When a
request names a model that is not loaded, the gateway asks the daemon to switch:
stop the running server, start the right engine, wait until it serves, then
forward the request. One engine alone cannot do that. An agent harness can send
its orchestrator to a model on Strata and a subagent to a model on NInfer through
the same address. One model server runs at a time on one GPU, so the two take
turns; the switch is the cost.

```mermaid
flowchart LR
    client["Client<br/>(agent harness, chat app)"] --> gateway["Gateway<br/>inference_gateway"]
    fronts["Desktop, tray, TUI, ib"] --> control["Control API<br/>control_plane, control_protocol"]
    gateway --> supervisor["Supervisor<br/>lifecycle, switch, GPU lease"]
    control --> supervisor
    supervisor --> adapter["Adapter<br/>backends::adapter(kind)"]
    adapter --> engine["Backend process<br/>llama-server, vllm, ninfer, ..."]
    gateway -. "forwards requests over HTTP" .-> engine
```

**What an adapter is.** A backend is an engine that someone else builds. The
adapter is the layer between it and Inference Brain: it knows how to start that
engine and how to tell that it is ready, and nothing outside it needs to. It has
two halves:

- **Data**, in `src/backend_kind/`: the `BackendKind` variant and its
  `EngineSpec` (`BackendKind::spec()`, whose `caps` are
  `BackendKind::capabilities()`): slots, prompt cache, shutdown, readiness,
  telemetry, the flags it reads (`knobs`) and the rules between them.
- **Code**, in `src/backends/<name>.rs`: an `EngineAdapter`
  (`src/backends/adapter.rs`) that names the server program (`program`) and turns
  a catalog row and a request into a launch command (`render`, pure: it starts
  nothing). Optional hooks: `passed_on` and `prepare_telemetry`.

The supervisor spawns, watches and stops the process; the gateway carries the
requests. An adapter does neither. It must not leak its engine into the rest of
the code either: a difference between backends is a field in the spec or a line
in the adapter, never an `if kind == ...` at a call site (style rule 12).

**Where to start.**

| I want to ... | Look at |
| --- | --- |
| add a backend | [Add a backend](#add-a-backend), `src/backends/`, `src/backend_kind/` |
| change how a launch is built | the adapter in `src/backends/<name>.rs`, shared steps in `src/backends/common.rs`, `src/launcher.rs` |
| change routing or switching | `src/inference_gateway/routing.rs`, `src/inference_gateway/switching.rs`, `src/supervisor/` |
| change a control route | [Add a control route](#add-a-control-route), `src/control_protocol/`, `src/control_plane/mod.rs`, [control-api.md](control-api.md) |
| change the desktop UI | `desktop/ui/src/` (React front end), `desktop/src-tauri/` (shell), `src/desktop/` (library side) |
| change an installer or recipe | `src/product/recipes.rs`, `src/product/recipes/`, [backend-installers.md](backend-installers.md) |
| add a test | [Testing guide](#testing-guide), `src/testkit/`, `tests/`, adapter pins in `src/backends/tests.rs`, supervisor tests in `src/supervisor/tests/` (`FakeHost` in `fake_host.rs` answers the GPU and process calls; `testkit::backend` supplies the fake server script) |

**Adding a backend, roughly.** The [checklist](#add-a-backend) has every field.

1. Add the variant to `BackendKind` and `BackendKind::ALL` in `src/backend_kind/mod.rs`.
2. Declare `<KIND>_CAPABILITIES` in `src/backend_kind/capabilities.rs` and `<KIND>_SPEC`, with its arm in `BackendKind::spec()` (`src/backend_kind/engine.rs`).
3. Write `src/backends/<name>.rs` with the `EngineAdapter` (`program` returns the `ProgramSpec` of the server program, `src/backends/program.rs`; `render` builds the command) and declare it in `src/backends/mod.rs`.
4. Register it in `adapter(kind)` in `src/backends/adapter.rs`.
5. Pin its arguments and refusals in `src/backends/tests.rs`.
6. Add its install recipe in `src/product/recipes.rs` and its support statement in [backend-installers.md](backend-installers.md).
7. Add an example catalog row ([configuration.md](configuration.md)) and run `scripts/check.sh`.

The compiler points at every exhaustive `match` you still owe.

## Overview

- One workspace, two packages. The library crate `inference_brain` builds `ib`
  (`src/main.rs`): the daemon, the command line, the terminal UI and the tray app.
  The member `desktop/src-tauri` (crate `inference-brain-desktop`) builds
  `inference-brain`, the desktop app: a Tauri window, tray and notifications over
  the library's `desktop` module, with no daemon and no GTK in the library's own
  build. Both are argument
  parsing and one call into the library
  ([decision 0001](adr/0001-library-first-single-crate.md)).
- The public API of the library is `backend_kind`, `cli`, `desktop` and `product`.
  Every other module is `pub(crate)`.
- The features `tray`, `host-performance` and `systemd-scope` are on by default.
  `--no-default-features` builds the headless daemon and command line, without D-Bus:
  a headless build keeps every backend in the daemon's cgroup (`systemd-scope` is the
  D-Bus call that gives each backend a scope of its own).
- Backends differ through data: `BackendKind::capabilities()` declares what a
  backend can do, and one adapter module per backend under `src/backends/` builds
  its launch command. Call sites ask the capability instead of branching on the
  kind (style rule 12). Only the adapter registry (`backends::adapter`), the install
  recipes of `product::recipes` and the migration of the legacy catalog keys in
  `config` still match on it.
- The library has no `#[path]` or `include!` for non-generated code. The one
  sharing of that kind is test code: the integration tests in `tests/` include
  the std-only parts of `testkit`.

## Module map

`src/lib.rs` declares the modules. They sit in ten layers, lowest first, and one
rule orders them:

> An edge may only go to the same or a lower layer, and the module graph has no
> cycle.

An edge is a `crate::<module>` path in non-test code, counted from the module
that contains it (the first path component under `src/`).
`tests/test_architecture.py` reads the edges and fails on:

- a cycle;
- an edge to a higher layer;
- a `crate::<name>` path that is not a module;
- a module that is in no layer or in two.

Its `LAYERS` table is the source of the layers below. The table is the
intended architecture, not the least that the edges need, and its `BASELINE` of
tolerated violations is empty and must stay so. Code under `#[cfg(test)]` is not
counted, so tests may reach any module. `super::` and glob imports are not seen
by the test, so a reviewer watches for them. A module moves up a layer only with
a one-line justification beside its name in `LAYERS`
([decision 0004](adr/0004-layered-modules.md)).

When a lower layer needs something that lives higher, the thing moves down, is
passed in as a parameter, or is reached through a trait that the lower layer
declares and the higher layer implements. Two seams do the last:

- `inference_gateway::GatewayHost`, implemented by `supervisor`;
- `platform::host::{ProcessHost, GpuProbe, HostClock}`, implemented next to the
  code they wrap, composed in `supervisor::host`.

`control_plane` also hands the supervisor an electricity checkpoint callback,
the same idea with a closure.

Catalog knowledge crosses the gateway seam as a typed value, because the
gateway may not import the catalog's owner. `supervisor::views` builds a
`protocol::routing::RoutingView` — one row per routable model, with:

- its key and its aliases;
- the id its server reports it under;
- the roles that resolve to it (each a name and the runtime mode it asks of
  this model);
- the mode names this model's launch can apply and the mode of the running
  launch — both private to the view, like the pool token, for no public row
  names a mode (R-7);
- the context it states;
- the slot facts of the launch (`parallel_slots`, `slot_context`,
  `effective_slots`, `slot_policy`, `pin`);
- the loaded and default markers.

The row's facts stand beside the allowlisted `PublicModelRow` the public port
publishes, derived from those facts and never written field by field, which is
what keeps a catalog's private keys out of a public answer.

The daemon publishes the view into the gateway's leaf cache when the state it
describes is in place:

- when it configures the gateway;
- when a launch is installed;
- when a catalog reload replaces the catalog the view is built from;
- when the model that ran stops, exits or is **reaped**. The reap publishes at
  its end, before any decision about the recovery that follows: a fallback
  delayed by backoff, or refused before it stops anything, leaves the port
  answering for a child that is gone.

A view carries the number of its publish, taken under the lifecycle lock. A
cache never takes a view of a lower number than the one it holds, so a refresh
that finishes after a publish cannot restore a state the daemon has left.

The async path reads that cache and nothing else. A cache stamped with an
earlier launch epoch is refreshed on a blocking thread through
`GatewayHost::routing_view`, one refresh at a time, like every other call that
takes the lifecycle lock. A cache nobody has published to never makes a request
wait for that lock, because it has no model to route from.

The flag of that one refresh is held by the request that took it, as a guard. A
request dropped at its `.await` (a client's reset drops the in-flight service
future) clears it with the drop, and the cache stays refreshable.

A start that fails after the public side was bound publishes nothing, which
leaves the port answering from the launch that is still there.

From that cache the gateway routes (`inference_gateway::routing`, between the
body and the admission). One top-level visit of the body reads the scalars the
gateway owns (`model`, `stream`, `id_slot`) and reads every other member's value
past without building it, so no tree of a request is built.

The visit is for a body that is JSON (a `Content-Type` of `application/json`, or
any structured type of the `application` tree whose subtype ends in `+json` with
a name in front of the `+`, the parameters cut at the first `;` and the case
ignored, or no content type and an object after the blank space) and non-empty.
An empty body, a multipart upload, a form, plain text or an octet-stream upload
names no model and is forwarded as it came — only a JSON body the visit cannot
read is a refusal.

The visit owns those three scalars and no other member: a client's
`thinking_token_budget` (vLLM reads it on the request, R-13) and its
`reasoning_effort` (a manual mode's parameter, R-7) are read past as the bytes
they are. The port writes no field of a request it did not get: the routed id,
and on a pinned launch the slot number, are the only members it ever rewrites.

It has no request-field table to consult and needs none: the routing view names
no backend, so a model whose engine declares nothing is forwarded the same bytes
and answers for them itself.

The name resolves through `RoutingView::resolve` — the key of a row, then its
aliases, then the id its server reports, then a **role name** of that row — to a
row, and to the mode the role asked for. A **served id several rows share** is a
**family name**: `RoutingView::served_family` is read on the name.

The port answers the family by the row that runs, by the row that aliases the id
— the family's preferred member, in place of the catalog's default — when a
stranger runs, by the default when no member aliases the id and the default is
of the family, and by the 404 beside the list when it is neither.

A name the catalog has and this port does not answer for is the switch, fence
then drain. The gateway fences the endpoint on the hibernation `State`, drains
the running streams by leaf reads of the gate, and asks the host once per round,
on the quiet fenced endpoint, to start the named model in place of the one that
ran, **in the mode a role asked for**.

The endpoint's identity is the pair (model, mode), so the same model asked for
in another mode is a switch through this same fence and drain; its dwell reads
the pair, its backoff is keyed by endpoint and model. The peek of the gate's own
state reads the pair and passes a request that names the plain key of the model
that runs, in whatever mode it runs, straight through.

`SwitchTarget::mode` rides the switch, and the host builds the launch from the
row's own mode table and refuses 409 `mode_not_applied` before it stops anything
when the row cannot apply the mode (R-7). The mode is part of the lifecycle
**ask** (`supervisor::SwitchAsk` → `LaunchAsk`), so the install of the launch,
the routing view it publishes, the hibernation target the sleep remembers and
the wake that restores it all name the pair the request asked for.

Nothing is written into the supervisor's state after the publish: a round the
host answers `Waiting` to is asked again, paced, and the joiners of one attempt
ask nothing. The fence travels into that call with the attempt and leaves when
the call has finished, so a client that walks away mid-call detaches the attempt
instead of reopening the endpoint under a step that stops the model it serves.

The guard that carries it settles a round that leader is gone to continue, by
one atomic handoff of the round — `ATTACHED`, `DETACHED`, `KEPT`, moved only by
compare-exchange — so exactly one of the two guards settles it in every
interleaving. The fence advances no epoch and owns no permit, so a request
queued under it waits for the switch's outcome and a stream that outlives a
handed-back fence keeps its completion.

The request is admitted after the switch and keeps its place on the model over
the whole stream. The slot ledger of the launch it routed to
(`inference_gateway::slots`) is what the request **the gate has started** is
counted against, the place taken after `try_start` granted the turn, so the
ledger never numbers a slot for a request the gate has not started and the
gate's serial rule never waits on a place the ledger holds back.

The place a pinned launch's request is given is written into its body by
`inference_gateway::pinning`. A name it has not is a 404 carrying the allowlisted
`PublicModelRow`s. A body that names two models at its top level, and a JSON
body whose top level cannot be read, are 400s. A request that names no model is
the model this port answers for — the loaded row, else the model the launch gate
would wake, else the catalog's default.

The `model` of the body the backend gets is the id that backend serves, written
over the byte span of the top-level `model` value the visit recorded. The splice
is one copy of `body[..start] + the id + body[end..]`, never a re-serialization
and never a table of the members: `launch::json_keys::value_at` is the reader of
one value's place, and it copies nothing. The declared length is kept in step.

The scan, the table and the splice run on a blocking thread, and the copy is
charged to the body budget for the body it copies and the value written into it
before a byte of it is allocated, as an owned `Reservation` guard taken on the
async side. The guard travels into the blocking step that makes the copy and
comes back out of it, and the request adopts it, so its bytes leave with the
request — answered, refused, and dropped at the `.await` when the client resets
its connection, the share of that address with them. A request whose two bodies
the budget cannot hold is refused, and the second body is never built.

The other peak of a request is what its body costs **when it is parsed**: the
host that prepares the conversation identity of an admitted inference request
builds a `Value` tree, writes the canonically sorted text the digests are hashed
from, and keeps the digest chain and the prompt text the identity is made of.

That peak is **counted** from the shape of the body:
`inference_gateway::budget::parse_cost` reads the bytes once, builds no tree,
and turns the values, members, numbers, keys, strings and nesting it saw into
bytes with constants that are `size_of` of the real types plus the container
slack of their allocation rule. The pass is not literally allocation-free: the
reader decodes a string carrying an escape into its own scratch, bounded by the
body it reads, whose bytes are reserved already (M-N1).

The count is never below what the parse builds, because every occurrence of a
repeated key is charged and a number by the width of its canonical text, not by
its span. A fixed multiple of the body's length is no bound for a body of many
tiny nodes.

It is charged to the same budget as one number, on top of the bytes of the body
it is parsed from, through the handle of that request's own `Reservation`: not a
second reservation, which is what bounds the body and its tree together and
moves the share of the address with the sum.

The counted peak is taken **before** the parse — `inference_gateway::charged`
runs the parse inside the room that was taken for it. It is spent in three
parts, each given back at the end of the thing it pays for:

- the tree's part with the tree;
- the identity's part riding the request's `Completion` until the response has
  drained;
- the identity's part riding the archive's **live context** as an opaque drop
  token (`conversation_cache` stores an `Arc<dyn Debug + Send + Sync>` beside
  the context and names no budget type). It is given back when that context is
  replaced, retired with it into `suspended`, or discarded — a life that runs
  through a whole sleep and, for a legacy write, until its SAVE is imported.

The host's step owns a copy of the body's bytes, and is charged for them by a
guard that rides the step, so a request whose future dies at the `.await` leaves
no uncharged buffer standing. A tree the budget will not pay for is built by
nobody: the request is **refused** with the body budget's own 503 and
`Retry-After: 1`, forwarded to no backend, and it records no `unknown_activity`.

The room is asked for **only where the host will build the tree**: its launch
and caching decision runs first — the policy on, the export prepared, the quota
in force, a backend whose conversations are prepared, the native slot proven
idle. A request the archive does not serve is charged as its body and forwarded,
never refused for a tree.

The live context and the request's completion hold **one** identity, shared
through an `Arc` (`Active::context`): a clone of the archive's live entry copies
the pointer and not the chain, so no clone stands resident with bytes the charge
does not name.

A name of the client's own that a refusal repeats is cut to 128 characters with
an ellipsis. The `model` of a non-stream answer is verified against the routed
id — the answer is read whole, to the length it declared, within the gateway's
cap on an answer it holds — and an answer that names another model is a 502
`identity_mismatch` and an event. Streamed frames pass through untouched.

The port answers `GET /v1/models` itself, in every phase of the launch
(`inference_gateway::model_list`): the rows derived from the published view —
the nineteen allowlisted keys, `created` (the second the catalog was loaded),
`loaded` and `vision` (whether the launch reads images) among them. The list
carries one row for each served id (`RoutingView::listed`: a served id several
rows share is the row that runs, else the row the routing table would send the
id to, `RoutingView::family_answer`) and then one for each role name, with the
facts of the row that carries the role.

No place in the queue asked, nothing woken and no backend dialed, and no wait on
the lifecycle lock. A cache of a launch that is gone is answered from while the
refresh it asks for runs as a task of its own behind the answer, and only a
gateway nobody has ever published to waits, for at most two seconds.

The backend's own list, with its files and programs in it, is never proxied to
this port. The same read is the document of one model: `GET /v1/models/{id}` is
answered with **that row** — the object the list carries, from the same
derivation — for a name the view resolves as the routing resolves a request's
`model` (a family name, a served id several rows share, documents the entry the
list shows for it, `RoutingView::entry_named`).

**Nothing below `/v1/models/` is proxied**: every other request of that subtree,
and every name the port has no row for, is the 404 with the list under `data`.

The words of every refusal are the `protocol::gateway` codes, which
`inference_gateway::reply` puts beside the `message` and the `type` of the
gateway's one error shape. A refusal carries the word of its own failure, and a
refusal that is a state of the launch is named from that state's **reason**
first (a fenced switch, a lease, a shutdown, a stop) and from its phase only as
the fallback. The fence of a switch puts the endpoint in the `Stopped` phase and
must not answer `stopped_by_user`.

The switch itself crosses the `GatewayHost` seam as `protocol::routing`'s
`SwitchTarget` and `SwitchAnswer`: the gateway may not import the supervisor, so
the target and the answer are data. The flow is `inference_gateway::switching`:
one attempt per endpoint and model — fence first, drain on leaf reads of the
gate with no host call, the host asked once per round on the quiet fenced
endpoint, and concurrent requests naming the same target joining that attempt
and asking nothing.

The host's cheap checks answer a call without the fence before any keyring, plan
or machine measure, so a waiting endpoint costs no `nvidia-smi`. The lifecycle
lock is taken within the `lock_budget` the gateway carries.

A round the host answers `Waiting` to is bounded by `switch_wait` and separated
from the next by `switch_retry` clamped to what the bound has left. It is the
guard that travelled into the host call — not the leader's future — that commits
a switch that landed, hands every other fence back, lands the answer the joiners
read and unregisters the attempt.

An attempt is never kept without an owner: a round the host answered `Waiting`
to, with the leader's future gone, is settled as terminal by that guard, and the
entry it removes is its own, by the identity of the attempt and not by the key
it was opened under.

Which of the two guards settles is **one** atomic state: the handoff of a round
is `ATTACHED` while the leader's loop owns it, `DETACHED` when the leader's
`Drop` finds the round stood at the host, and `KEPT` when the guard hands a
`Waiting` round back. Each side moves it by compare-exchange and settles when it
finds it already moved, so the client that disconnects between the guard's check
and the leader's next poll leaves no ghost entry standing.

The dwell and the backoff live in the same flow: `reserve_switch` refuses a
switch away from the pair a model became ready in less than
`gateway_switch_dwell_secs` ago while it runs requests — the model in another
mode is that same brake — and a target whose switch failed is refused for 30 s.

A host refusal answers the client a generic sentence naming the model — the
paths, programs and sentences of the failure go to `gateway_switch_failed` in
the event log, at most once a minute — except the memory preflight's 409, the
control API's own guidance, which carries no local path. The client's
`x-inference-brain-override` header is ignored on the public port (the door is
`ib switch --override` on the control socket) and is stripped before the request
reaches the backend.

A switch that landed is a `gateway_switched` event, written by `switch_landing`
once the launch is ready. A launch that ends before that is a failed switch (the
backoff, `gateway_switch_failed`, and the requester's 503 `model_unavailable`),
and the supervisor parks the fallback in its place (`supervisor/failed_load.rs`)
so the port is not left dead. A gate refusal (a lease, a stop) is a state and
records neither.

The catalog's routing word (`[settings].gateway_routing`, read when the daemon
starts and carried to the gateway in `Limits::routing`) decides what the decision
table does with a name the port does not answer for:

- `route`, the default, is the table above: the name is the switch.
- `fixed` keeps the table and turns the one answer that moves the endpoint, the
  switch, into a 409 `model_not_served` (`routing/decide`).
- `loaded` (`routing/loaded`) leaves the name aside: the model the port answers
  for — the one that runs, else the sleeping one the launch gate would wake —
  serves any name, a name of another model and a name the catalog does not have
  included, and no switch, fence, `model_not_found` or `mode_not_applied` is
  made for it. The rows that read no name (an unreadable body, a body that names
  a model twice, a gateway nobody has published to) and the gate's own answers
  are the same under all three.

The request is forwarded with the id the model serves spliced into its body,
counted by `role_usage` under the name it sent, and a name that is none of the
model's is said once in the event log (`Notices::say_once`).

In every word `RoutingView::listed` puts the model the port answers for first,
so the list a client reads names the model that serves before the catalog's
other models.

The layers, lowest first:

- **L0** foundations: nothing here uses a higher layer.
- **L1** the catalog, the launch description and small state files.
- **L2** backends and the services built on the catalog and the launch types.
- **L3** startup readiness and the public inference port.
- **L4** the model lifecycle owner, which also implements the gateway's host trait.
- **L5** the context-size probe, which restarts models through the supervisor.
- **L6** the serial command worker and the published snapshots.
- **L7** the control API routes.
- **L8** the daemon runtime.
- **L9** front ends, the desktop shell's core and the command line.

| Layer | Module | Purpose |
| --- | --- | --- |
| L0 | `sync` | `LockExt` and `RwLockExt`: poison-recovering locks. |
| L0 | `file_memo` | `FileMemo`: what was read out of files, kept until one of them changes. |
| L0 | `clock` | The wall clock as Unix milliseconds, the millisecond saturation the wire needs, and `instant_ago` (an `Instant` stepped back without panicking). |
| L0 | `args` | Filters for the hand-rolled command lines of `ib`, its daemon and the tray app. |
| L0 | `ident` | The one validator for names that become part of a catalog, a credential store or a path. |
| L0 | `human` | Quantities as a person reads them (byte sizes). |
| L0 | `units` | `Pid`, `Port`, `Generation` and `Mib`: the quantities that cross module boundaries, each in a type of its own. |
| L0 | `identity` | Names and digests that identify a model key or a launch. |
| L0 | `platform` | The operating-system boundary: owned processes, files, standard streams, IPC, scopes, session, paths, signals, the GPU and the machine's own facts. |
| L0 | `backend_kind` | `BackendKind` and `EngineSpec`, the record each kind declares about its engine: capabilities, readiness, knobs, vision, telemetry and refusal lines. |
| L0 | `http_lite` | One bounded HTTP/1.1 client for the control socket and the backends' loopback ports. |
| L0 | `backend_http` | The facade for calls to a local backend: telemetry, readiness, shutdown, slot cache. |
| L0 | `control_error` | `ControlError`, the categories at the lifecycle and control boundary, and the error JSON. |
| L0 | `performance` | Collectors and parsers for the throughput and request timing each backend reports. |
| L0 | `telemetry` | The event log and the request history, and the types of their `/events` and `/requests` bodies (`telemetry::wire`: L0 cannot use `protocol`). |
| L0 | `telemetry_history` | The last hour of speed, busy time and power. |
| L0 | `request_history` | The last 240 finished requests of the launch, for a speed figure over a range longer than the ring of last ones. |
| L0 | `host_power` | Power and energy of the CPU package, read from `sysfs`. |
| L0 | `credentials` | The user's operating-system credential store, referenced from the catalog. |
| L0 | `daemon_launch` | The command that starts the idle daemon, shared by the tray app and the GUI. |
| L0 | `model_file` | The facts of a model file, read **without reading the file whole**. |
| L0 | `preflight_facts` | `PreflightFacts`, the typed `preflight_facts` object of a memory-preflight finding, re-exported by `protocol::preflight` for the event log and replies. |
| L1 | `launch` | The launch request and command types, option helpers and `LaunchPlan`, which carries a launch and its read-off facts. |
| L1 | `config` | The catalog and its settings: `Config`, `ModelConfig`, the runtime mode profiles, roles, the user catalog parser, the host settings and the model card archive. |
| L1 | `host_config` | The load order: catalog, user catalog, machine-local overlay, environment; the resolution of runtime programs and of paths beside the file that holds them. |
| L1 | `config_edit` | Optimistic catalog edits: stage, validate, publish atomically. |
| L1 | `profile_edit` | The text of a typed profile edit: lifted knob edits, the value splice and the comment-keeping rewrite. |
| L1 | `runtime_modes` | Runtime-mode profiles for backends that change mode by restarting: the built-in tables and the rows a catalog declares. |
| L1 | `model_slots` | Parallel-slot facts of a catalog entry, read from its launch arguments. |
| L1 | `electricity` | Raw request electricity evidence. |
| L1 | `raw_logs` | The bounded store of a child's raw output. |
| L1 | `gpu_lease` | Bookkeeping for clients that borrow the GPU. |
| L1 | `hibernation_policy` | The opt-in, machine-local hibernation preferences. |
| L1 | `control_http` | Request framing for the one-request-per-socket control API. |
| L1 | `last_model` | The last-model file and the decision of what a restarted daemon loads first. |
| L1 | `protocol` | The control API contract: request bodies, the status and models DTOs, the routing view, gateway codes and preflight facts. |
| L2 | `backends` | One adapter per backend: `build_command` and `render` turn a launch row into the engine's command, with shared builder steps and `builds` feature rules. |
| L2 | `launcher` | Resolves a request into a `LaunchPlan` through the adapter and validates it: the fit rules, the memory preflight and the plan's one reader. |
| L2 | `model_profile` | The fingerprint of an effective launch, used by the history and the caches. |
| L2 | `model_history` | Measured performance per launch profile, persisted. |
| L2 | `active_energy` | The energy used while the model worked on a request. |
| L2 | `energy` | CPU-package and GPU-board energy over time, while the daemon runs; the tariff timeline; prices applied here. |
| L2 | `doctor` | `ib doctor`: checks a catalog against this machine. |
| L2 | `gpu` | The GPU collector, the wait for device memory to return, the `nvidia-smi` helper, the query ladder, the lease-holder marking and the running model's share. |
| L2 | `host_performance` | Power-profile holds around backend preparation and run. |
| L2 | `process_lifecycle` | Spawn and teardown of backend process families, with the OOM-score setting and the transient systemd scope that let `systemd-oomd` pick the engine alone. |
| L2 | `backend_shutdown` | Best-effort HTTP shutdown of a native backend before its group is terminated. |
| L2 | `pre_start_hook` | Asks a GPU tenant outside Inference Brain to let go before a model starts. |
| L2 | `prompt_cache` | Save and restore of a llama.cpp slot across a switch. |
| L2 | `cache_writeback` | A bounded, cancellable durable copy of a captured cache file. |
| L2 | `conversation_cache` | Bounded persistent snapshots for the native single slot. |
| L2 | `hibernation` | Inference admission and the idle lifecycle (`Phase`). |
| L3 | `readiness` | `StartupProgress`, the transition snapshot, the readiness and restore watchers. |
| L3 | `inference_gateway` | The stable loopback inference endpoint with admission. |
| L4 | `supervisor` | Owns the model process and the approval sidecar; one submodule per responsibility. |
| L5 | `context_probe` | Context-size estimates and the measured search. |
| L6 | `control_plane` | Serial lifecycle commands and the published snapshots that serve reads. |
| L7 | `control_protocol` | The routes of the control API. |
| L8 | `daemon` | The control-socket server, its connection handlers and the performance sampler. |
| L9 | `app` | `ib app`: the tray app that owns the daemon. |
| L9 | `tui` | The terminal dashboard. |
| L9 | `product` | Product services shared by the desktop app and the command line: setup, catalog edits, runtime registration, jobs. |
| L9 | `cli` | The `ib` command line: parsing and dispatch. |
| L9 | `desktop` | The desktop shell's core, in the library and beside the tray app and the terminal UI. |

### L0

- `sync`: `LockExt` and `RwLockExt`: poison-recovering locks. The only caller of the std lock methods.
- `file_memo`: `FileMemo` keeps what was read out of a file (an engine's option table, a GGUF header) until its length or modification time moves.

- `clock`: The wall clock as Unix milliseconds, the millisecond saturation the wire needs, and `instant_ago` (an `Instant` stepped back without panicking).

- `args`: Filters for the hand-rolled command lines of `ib`, its daemon and the tray app.

- `ident`: The one validator for names that become part of a catalog, a credential store or a path.

- `human`: Quantities as a person reads them (byte sizes).

- `units`: `Pid`, `Port`, `Generation` and `Mib`: the quantities that cross module boundaries,
  each in a type of its own. They serialise as the plain number. Also the named width changes that
  saturate instead of wrapping (`saturating_u32`, `to_i64_saturating`, `f64_to_u64_saturating`,
  ...).

- `identity`: Names and digests that identify a model key or a launch. Pure functions.

- `platform`: The operating-system boundary: owned processes, files, the process's own standard
  streams, IPC, the time since boot with suspend counted, transient systemd user scopes, what the
  desktop session runs at login, paths, signals, the GPU, the machine's own facts and the host
  seams. The home of `unsafe` code, of every bare `Command` call and of every `/proc`, `/sys` or
  `/dev` path.

  - The files: `fs::ensure_user_dir`: a per-user directory is created 0700 or refused, never
    repaired.
  - `fs::ensure_named_dir`: the directory of a socket the operator named is a real directory of
    this user or root that others cannot write to, or is refused.
  - `fs::open_regular_within`: a file whose path somebody else chose, such as an engine's program,
    is opened only when it is a regular file within a size, following links and never waiting for
    a writer, so a FIFO or a device is refused.
  - Standard streams (`stdio`): `error_line!` and `out_line!` say a line without the panic that
    `eprintln!` makes of a stream nobody reads, which the daemon's stop must not meet when its
    owner has died.
  - `release_stderr` points standard error at the null device, which a daemon started with
    `--release-stderr` does once it serves, so that the pipe its owner read for a start failure is
    given up. On Unix the descriptor is replaced and the pipe closes there. On Windows the
    process's standard-error handle is replaced, and the handle that *was* standard error is left
    open and made non-inheritable, because the C runtime and a write under way on another thread
    may hold it. Closing it under a holder can hand that holder's next write to a handle number the
    system gave to another object, while a child of the daemon must not carry the pipe along.
  - IPC: `ipc::connect_before` reads the serving user id of every control-socket connection and
    refuses a user who is neither the caller nor root.
  - `ipc::listener_readable` waits until a client is waiting on a listener or a timeout has
    passed, `poll` on Unix and `WSAPoll` on Windows, and sleeps the whole timeout when the wait
    itself fails, a signal that interrupts it included. The Windows wait runs on a real Winsock
    `AF_UNIX` listener and has been compiled and never run, so its every failure ends at the old
    50 ms sleep.
  - Boot time (`boot`): `CLOCK_BOOTTIME` on Linux, `GetTickCount64` on Windows, the monotonic time
    since the first call elsewhere.
  - Scopes (`scope`): a process moved into a scope of its own by `StartTransientUnit` on the user
    manager's private socket, checked in `/proc/<pid>/cgroup`, refused for a headless build, other
    systems and a test process. Every outcome is a typed `ScopeError`, and `UserManager` is the
    seam a test fakes.
  - The login session (`session`): whether it runs the XDG autostart entries, from systemd's
    `xdg-desktop-autostart.target` asked through an owned `systemctl --user show` and from
    `XDG_CURRENT_DESKTOP`. A pure rule over a reading, kept for thirty seconds, and no reading at
    all in a test process.
  - Paths: the per-user default control socket, slot cache and staging area of Unix,
    `paths::user_runtime`. The product's data root and its `runtimes` folder, `paths::data_root_in`,
    the one rule `product::paths` and the launcher both read. The guard that keeps a test away from
    the person's own places, `paths::refuse_in_test_process`, which also stands before the product
    data root and the Windows `Run` value. And `paths::installs` names the places of *other*
    programs — LM Studio's models and runtime folders, the Hugging Face hub cache, the `PATH`
    directories — for `desktop::scan`, from an injected environment, and touches no disk.
  - The GPU: NVML loaded at run time (on Windows from the system directory alone), and the bounded
    `nvidia-smi` helper where NVML is missing or fails.
  - The machine's own facts: boot id, memory, physical cores, sysfs.

- `backend_kind`: `BackendKind` and `EngineSpec`, the record each kind declares about its engine.

  - Its `capabilities()` table, the artifact arguments it validates, its listen flags, the flags
    the supervisor adds to its launch, and the rules that detect what an installed build can do
    (`features`).
  - The knobs it exposes (`knobs`: `Knob`, `KnobDecl`, `ValueRule`, `Precedence`, the flags that
    write each setting, the rule for its value and how repeats and sources combine).
  - How a launch is known to serve (`readiness`: a health endpoint to poll, or the markers of its
    log and the longest a start may take), the request-log schema versions its telemetry reads
    (`telemetry_schemas`) and its official project page (`project_url`, optional; the support row
    carries it to the Engines screen, which links it).
  - How the kind turns images on (`backend_kind::vision`): a `VisionSwitch` in every capability
    table, one of the row's projector key (llama.cpp), the projector key with the `--vision` flag
    (Strata), or the flag alone (NInfer).
  - Also the row's projector key with one engine word behind the launcher's wrapper and a reader
    program that the engine's launch template names (Edge0, `ProjectorInTemplate` with its
    `TemplateReader`), or the engine's own decision (vLLM, FreeToken).
  - Also one flag with a word of the engine's own and nothing that stands on a card at rest
    (Basalt, `FlagWithValue`, whose `adds_nothing_to_the_card` is what the placement asks) or no
    images (PolyStrata), so no call site branches on the kind to switch images.
    `backend_kind::vision_tests` pins each kind's declaration to its artifact and knob tables.
  - Where its request telemetry comes from, as data (`backend_kind::telemetry`): a
    `TelemetryStrategy` is either one of the sources Inference Brain reads (`llama-cpp-metrics`,
    `ninfer-request-log`, `freetoken-stats`, `strata-metrics`, `basalt-metrics`) or
    `Unavailable(TelemetryGap)`, a reason with a stable machine word (`not_read`) and a sentence
    for a person. The field is required in every capability table and
    `backend_kind::telemetry_tests` iterates `BackendKind::ALL` and fails a kind that has neither a
    source nor a well-formed reason, so a new kind cannot ship a silent gap.
  - The kind also declares, per engine, the line it prints when it refuses a start
    (`backend_kind::refusal`: `BackendKind::refusal_prefix`, Basalt's `[server] error:`; the others
    have none). The first such line of a launch that is not ready is the reason of the start
    (`readiness::StartupProgress::observe_refusal`), which the status document serves as
    `startup.last_error` and the supervisor puts into a `model_start_refused` event (error) and
    into the words of the exit's events.
  - A knob declaration also says which of its fields the server applies in the order of the
    arguments (`ordered`) and the words of the typed profile that the engine spells differently
    (`words`: `mtp` is `draft-mtp` to llama.cpp).
  - And the option an engine's own command-line word travels behind (`wrapper`: Edge0's
    `--strata-arg`, one occurrence per word, so that its thinking level reads, lifts and renders
    like any other flag).
  - The constraints between options are `rules` on the spec (`Rule`: `Requires`, `Excludes`,
    `Implies`, `Range`, `ObservesRawFlag`). R-01, R-03, R-04, R-06 to R-08 and R-14 to R-18 are
    data in `llama_cpp_knobs`, `ninfer_knobs`, `strata_knobs` and `polystrata_knobs`. R-05 is the
    slots closure and the default count. R-11 and R-12 are the `disables` of the slots capability.
  - The constraints that need a fact of the **model file** are `file_rules` on the spec
    (`FileRule`: `CacheBlockDividesHead` and `SpeculativeNeedsFileHead`, the data in
    `llama_cpp_knobs`), judged by `launch::file_rules` over the launch and the GGUF facts of the
    file it names, and their finding is a warning that changes nothing.
  - R-02 divides the attention head by the block of the K/V cache type. R-10 asks for the MTP head
    a `draft-mtp` launch runs from the main file, `unless` the launch names a draft model of its
    own.
  - `Test::Item` is how a rule reads a comma-list field such as `--spec-type` over all its
    occurrences, and a list naming `none` states no item at all, because the engine's own parse of
    such a list turns the feature off whatever else it names.
  - R-09 is not evaluated: FreeToken's page size is a fact of the running engine and not of the
    file, and nothing in the launch description states it.
  - R-13 is no rule over the arguments at all: it is `request_fields` on the capabilities table —
    the word an engine reads on the request (vLLM's `thinking_token_budget`) and the start
    arguments that would fix it. The adapter refuses it in the row, the preset and the request
    (`backends::common::reject_request_fields`) and the public port forwards it untouched,
    injecting none of its own.
  - What the first-run choice of an engine reads (`backend_kind::profile`, R2-1). An
    `EngineProfile` in its capability table (`capabilities().profile`) says whether it needs a
    graphics card (`GpuNeed`) and which makers' cards it can use (`GpuVendor`; empty is any).
    It also says what it is built to be fast at (`ThroughputFocus`: general,
    mixture-of-experts offload, one card, many requests, frugal) and which models it reads
    (`ModelFormat`: GGUF, GGUF plus prepared files, its own format). The values are declarations taken from the adapters, the install recipes and
    the support rows, not measurements; `product::engine_recommendation` orders engines by them
    only where no measurement decides.

- `http_lite`: One bounded HTTP/1.1 client for the control socket and the backends' loopback ports.

- `backend_http`: The facade for calls to a local backend: telemetry, readiness, shutdown, slot cache.

- `control_error`: `ControlError`, the categories at the lifecycle and control boundary, and the error JSON.

- `performance`: Collectors and parsers for the throughput and request timing each backend reports.

- `telemetry`: The event log and the request history, and the types of their `/events` and
  `/requests` bodies (`telemetry::wire`: L0 cannot use `protocol`). A `preflight_warning` event
  carries the figures of the check beside its sentence, as the reply's `preflight_facts` object —
  the type is `preflight_facts`, a module of this layer, for the same reason.

- `telemetry_history`: The last hour of speed, busy time and power.

- `request_history`: The last 240 finished requests of the launch, for a speed figure over a range longer than the ring of last ones.

- `host_power`: Power and energy of the CPU package, read from `sysfs`.

- `credentials`: The user's operating-system credential store, referenced from the catalog.
  `presence` asks it whether a name is stored (a read whose value is zeroed on the spot), the one
  question the stores let a name be asked without a value leaving them.

- `daemon_launch`: The command that starts the idle daemon, shared by the tray app and the GUI.

  - It refuses a socket path longer than a socket address holds (`platform::ipc::check_socket_path`)
    before a process exists, and moves the daemon it spawned into a systemd scope of its own where
    it can (`platform::scope`; the app prints one line when it cannot).
  - It pipes the daemon's standard error to its owner for the start only (`spawn_idle` spawns it
    and attaches the reader, so the two cannot be told apart; the command carries `--release-stderr`,
    and the daemon points its standard error at the null device once it serves).
  - `start_log::StartCapture` copies it on a thread of its own, ending when the daemon closes the
    stream, into `daemon-start.log` in the log folder (0600, the last start's file kept as `.1`,
    64 KiB a file, the stream read to its end whatever the file does; the diagnostic package never
    carries it). It keeps the last 16 KiB in memory, from which `reason_of` takes the last
    meaningful line (or the `error:` headline of the failure's last lines) for
    `AppError::DaemonExitedDuringStart`, `DesktopError::DaemonExitedDuringStart` and
    `ProductError::SupervisorExited`.
  - A daemon that dies after it answered has given the pipe up, so it leaves its last words in a
    file of the log folder.
  - `last_words::LastWords` is the daemon's half: armed when it serves, which removes the file of
    an earlier run and hooks a panic on the main thread.
  - The error it ends on is written through `platform::fs::write_atomic`, 0600, at most 4 KiB,
    every line through the scrubber the command line passes in, because `product` is above the
    daemon. `last_words::Since` is the owner's (the headline of a regular file, never a link, read
    bounded and only when newer than the spawn).
  - `app::daemon_child::DaemonExit` carries it as `AppError::DaemonExited` for `ib app`, the tray
    app's notification and the desktop window's `Notice::DaemonGone`; an attached daemon has no
    handle and no file of ours to trust, so it is told by its missed pings alone

- `model_file`: The facts of a model file, read **without reading the file whole**.

  - `model_file::gguf` is the bounded GGUF reader: `read` walks the header, the key/value table
    and, only for a caller that asks (`Want::TensorNames`), the tensor-info names — incrementally
    through a `BufReader`, never past them — and `read_counted` says how many bytes it pulled out
    of the file beside the metadata.
  - The file is not trusted: the metadata (128 MiB), a string (16 MiB), an array (16 Mi elements)
    and a tensor count (1 Mi) are capped, every length is checked **before** it sizes a buffer, an
    allocation or a loop, and over a cap the answer is a typed `GgufError`, never a panic and never
    an out-of-range slice.
  - `GgufFacts` keeps the context length, the layer and attention dimensions, the architecture and
    the base models the file names (`general.base_model.<n>.repo_url` and `.name`, at most eight
    of each, short text only: what ties a fine-tune to the family of `pairs/context.toml`).
  - The head counts (`LayerCounts`: the one number every layer that attends agrees on —
    `shared()` — and `Varies` when they state more than one, or none attends), and the attention
    head size.
  - A model that writes the head counts **per layer** (a hybrid or sliding-window one) has its
    array **folded while the reader walks it**, so the reader carries the running answer and never
    the elements, and the array cap bounds the bytes read and not the heap.
  - The sum of a per-layer key/value head count (what a hybrid model's cache is sized from), the
    sliding window and which layers use it (a flag per layer, and the key/value heads of each
    layer, kept layer by layer for a model of at most 1024 layers, with the head sizes of the
    sliding layers `attention.key_length_swa` and `attention.value_length_swa`).
  - The latent rank of an MLA model and the original context of a rope-scaled one, and the MTP
    head as the `<arch>.nextn_predict_layers` key with the `blk.<n>.nextn.*` tensor as its second
    witness.
  - A field the file does not state stays `None`, which is **unknown** and never "absent".
  - The five fields the context probe has always read are strict (a value that is not an integer
    is a `GgufError`, as it was). The head counts, the cache facts above and the MTP key are
    lenient (a value of a shape the reader does not know is stepped over and the field is
    unknown), so a key only the file rules read never fails a read the probe could make.
  - Keys are matched by suffix, whatever architecture prefix they carry. Shared by
    `context_probe` (the context estimate) and `launch` (the file rules R-02 and R-10); it names
    no module of a higher layer.
  - `model_file::ninfer` reads the v3 entry header and bounded JSON directory of a single-file
    Qwen4 artifact. It sums the PLE objects referred to by the model’s own bindings after
    checking the payload length, boundaries and exclusive ownership.
  - `model_file::quant` names the quantisation a GGUF states in `general.file_type` (`17` is
    `Q5_K_M`; `GgufFacts::file_type`), which the registration of a model file writes into the new
    row's `quant` (`product::registered_quant`).
  - `model_file::chat_template` answers, from a path, whether the file's chat template asks the
    model to think (`GgufFacts::thinks`: the two words of a template that thinks, a template of
    another shape, past its bound of 256 KiB, or no template at all being **unknown**). And
    whether it names an image part (`GgufFacts::reads_images`: `'image'`, `image_url`,
    `<start_of_image>`, `[IMG]` and the like give `Some(true)`).
  - Every other file, one whose template names none included, is **unknown**, because MiniCPM-V,
    InternVL and Phi-3.5-vision write their image part in the prompt a client builds. The offline
    signal for the images switch, beside `projection_dim`, the width a picture reader's
    `clip.vision.projection_dim` projects to, which must be the embedding width of the model it
    is attached to.
  - The registration of a model file writes the answer as the row's `reasoning` capability
    (`product::registered_reasoning`), so the gateway, the roles and the window read the same
    fact, and `desktop::facts` shows it beside the MTP head.
  - `model_file::parameters` works out a model's **total** parameters from what `GgufFacts` kept
    (`general.parameter_count`, the size class of `general.size_label`, and the elements of every
    tensor of every shard; a stated total the tensor table contradicts by more than a factor of
    two gives way to the count). And `supervisor::kv_shapes` memoises the answer with the rest of
    the artifact's figures, and the `/models` row serves it as `total_parameters_b` ([control
    API](control-api.md#total-parameters-in-the-model-rows)).
  - `model_file::soundness` says whether a file named like a GGUF is a whole one — not empty, the
    magic, a header and tensor table the reader walks, and tensor data inside the file
    (`GgufFacts::data_end`, the end of the table aligned plus the furthest tensor) — from the
    table alone.
  - `product::file_fault` asks it of every shard, memoised per version of a file, and the product
    refuses such a file when it is added (`ProductAction::RegisterModel`) and before a start would
    stop the model that runs (`service::start_check`, which also refuses a card whose file is
    gone). And the catalog summary carries the fault (`ModelSummary::file_fault`) so the window
    counts the card as needing attention.

- `preflight_facts`: `PreflightFacts`, the typed `preflight_facts` object of a memory-preflight
  finding: the model key and the MiB figures the daemon's sentence was written from, with
  `from_object` reading one leniently (an object this build cannot read costs the numbers, not the
  words) and `facts_field` the deserializer a reply body uses. It sits in a foundation module, and
  `protocol::preflight` re-exports it, because the event log (`telemetry`) writes the same object on
  a `preflight_warning` event and `telemetry` cannot use `protocol`.

### L1

- `launch`: The launch request and command types, option helpers, quoting for display, and
  `LaunchPlan`, the value that carries a launch from the rendered command to the one that runs,
  with the facts read off it once.

  - The facts of `PlanFacts`: slots, the slot shape (what the launch runs at once and how it
    shares its context), the slot window (what one request may use and what the slots share,
    behind `LaunchPlan::admission`), offload, where it is published, the knob values without
    sources.
  - Also `ModelSlots`, which `model_slots` re-exports, and the VRAM estimate `/models`
    publishes for a model that has never run (`launch::estimate`: one `EstimateInput`, filled from
    a plan's `LaunchFacts`, whose parts are the weights, the engine's allowance, the KV cache and
    the projector on its card).
  - What a launch states about its cache (`launch::kv_precision`, which reads the cache types off
    what the **built command** states for the engine's knobs). So a plan made from a built command
    reads as the plan that resolved it, matches their words exactly as the engine does over its
    `kv_types` table, and leaves the cache unknown for a type the table does not name.
  - The dimensions of the model's cache (`launch::kv_shape`). It covers the layers that hold a cache
    at all — a hybrid-attention model states `full_attention_interval = n` and attends in the
    layers where `(i + 1) % n == 0` alone, llama.cpp's own rule —. Also the key/value heads, head
    sizes and sliding window of a model file's metadata (the sliding layers sized apart from the
    global ones where the file states the heads and the flag of each layer). And the fixed
    recurrent state of the layers between them — `(conv_kernel - 1) x (inner_size + 2 x group_count
    x state_size) + state_size x inner_size` f32 per sequence, llama.cpp's `n_embd_r()` and
    `n_embd_s()`, read from the file's `ssm.*` keys —, the calibration of 16 KiB a token when the
    file states too little, MLA as the calibration for its key side.
  - The bytes the two make (`launch::kv_size`: tiers of
    layers that cache alike, the engine's `kv_rules` such as the TurboQuant build's head padding,
    raised key side and edge-layer values (of those ends, only the layers that attend), and the
    recurrent state once per slot and never per token, `None` where a rule needs a fact the shape
    lacks).
  - What it loads beside its weights (`launch::projector`: the `mmproj` path the command names and
    the engine's offload switch, with `ProjectorBytes` as the estimate's state — nothing, bytes
    weighed, or unknown; a reader the engine starts on demand,
    `VisionSwitch::reader_on_demand` (Strata), holds nothing between pictures and is
    `Projector::OnDemand`, counted as nothing unless the launch decodes two requests at once).
  - Whether the launch reads images at all (`launch::vision::reads`, over the kind's
    `VisionSwitch`: `Some(true)` for a command that loads a projector or states the engine's flag,
    `Some(false)` for an engine that could be told to and a launch that does not, or an engine
    that reads no images, `None` for an engine that decides by the model). It is the `vision` of
    the `/models` row.
  - How far its model can be stretched (`launch::max_context`: the length the file states,
    including the architecture-specific context length in a Basalt v2 pack’s embedded metadata,
    widened by the rope scaling the launch applies, `None` for a file that says nothing).
  - How far it **may** be stretched by evidence (`launch::context_reach`). The family of
    `pairs/context.toml` a row belongs to, by its repository, the base model its file names or a
    name, guarded by the file's length and architecture. The stops the Memory slider offers past
    the file's length only where a `yarn` record lists the engine, the edits an extended size comes
    with, and how the launch's own rope words stand to that offer, `none`, `managed` or `custom`.
    Its table types and rules are `launch::context_reach::table`.
  - The fields that leave a row (`launch::lift::unset`, the
    opposite of a lift: raw occurrences out of `args`, the typed place cleared).
  - The knob readings of a launch (`Sources`, `ResolvedKnobs`): what the row's keys and arguments,
    the preset's and the request's say about each declared knob, in the spelling written, with the
    source that stated it. Also the readings the command dropped, the notes an adapter has for
    what it left out and the readings that need a build feature the build was not seen to have.
  - `launch::resolve` writes the typed profile of a row as an engine's arguments and judges the
    rules over the readings of a launch. A rule a raw argument breaks is a finding kept on the
    plan; a rule a typed knob breaks refuses the launch (the two cells that speak for
    `reasoning.mode`, llama.cpp's mode and Strata's effort level, are in `launch::reasoning_cells`).
  - The typed figures that Strata and PolyStrata bound by the memory (the reply length, the
    resident window of the cache) are lowered to it before the render by `launch::follow`, and the
    preview says which ones follow.
  - `launch::lift` is the other way (`lift` moves the group of an edited field out of a row's
    `args` into its profile, leaves every other token where it was, and returns the arguments and
    the account of what moved, writing nothing).
  - `launch::file_rules` judges the rules that need
    a fact of the model file (R-02, R-10) over a plan and the GGUF facts of the file that plan
    names, from the `file_rules` data of the engine, and says (`wants`) how far into the file they
    could look for a launch, `None` when none can fire. It reads no file, and neither does
    `LaunchPlan::resolve`. Their finding is a warning, recorded on the plan beside the findings of
    its arguments by `LaunchPlan::record_file_rule_findings`, and a file rule never refuses.
  - The cache types are the same data both ways, one table (`EngineSpec::kv_types`, whose rows
    hold the block's values, its bytes and the size the engine pads a head to). R-02 divides the
    head by the values of the block of each cache type the launch states (the `turbo*` types pad
    the head to a multiple of 128 first), and the estimate costs a token of cache by the bytes of
    that block. R-10 asks for an MTP head when `draft-mtp` is among the `--spec-type` items, in
    any comma list or repeated option (a list naming `none` is no speculation, and asks for no
    head), and makes no finding when the launch names a draft model in any of its spellings,
    because the head is then loaded from that file.
  - Not judged: the draft cache types (`--cache-type-k-draft`, `--cache-type-v-draft`) of an MTP
    head that runs on the main file, the sliding-window head sizes, a model, a draft or a cache
    type set only through the environment, and a split file read from a shard other than the
    first.
  - `launch::params` reports the options a command line states, and a word of a `request_fields`
    declaration is not one of them: no launch states it (R-13).

- `config`: The catalog and its settings.

  - `Config`, `ModelConfig`, and the runtime mode profiles a catalog declares as data
    (`runtime_mode_profiles.<name>`: a name and `ModeRow`s, validated at the load with refusals
    that name the profile and the mode, and resolved against the built-ins for every row of the
    catalog it ends up in, R-T096-1 and R-T096-2).
  - Roles: `Role`, a name mapped to a model and a mode; a role named like any name of its own
    model — its key, one of its aliases, the served model id of its entry — is refused at the
    load, for those names route to the model and the role's mode would be dropped.
  - And the user catalog parser (`UserCatalog`, layered by `host_config`).
  - `config::migrate` (the pure rewrite of a v1 catalog text to schema 2) and `config::text` (the
    catalog as text: its rows by position, and the check that a render reproduces a file, for the
    writers that must leave every other byte alone).
  - The host settings of this machine (`HostSettings`, from the local overlay only), which an
    adapter reads to fill in what a launch leaves open (FreeToken's `--gpu`, llama.cpp's `-t` and
    `-tb`, whose default is a thread per physical core of `platform::machine`).
  - `config::archive` is the model card archive as data: `[models.source]` (`ModelSource` —
    `repo`, `revision`, `files`, `sha256`, with the one shape rule the loader runs, that a recorded
    digest list is empty or one per file). And `[models.archive]` (`ModelArchive` — `archived_at`
    as UTC RFC 3339 to the whole second, and `freed_bytes`), whose **presence is the archived
    state**.
  - The load refuses an archived row named as `default_model` or `fallback_model`
    (`DefaultModelArchived`, `FallbackModelArchived`, by key and by alias, through the row the
    roles and the settings resolve to) and a source whose digests and files do not match.
  - `Config::launchable_model` is the one door every start goes through and answers a card with
    `ModelArchived` naming the row it resolved to.
  - `Config::resolve_model` keeps resolving it (a preview, a dry run, a listing reads the card),
    and `archived()`/`archived_count()`/`roles_naming_archived()` are the reading the doctor and
    the views use.
  - A row of an archived model keeps every knob it had, and the row's `source` is where a
    re-download asks from.

- `host_config`: The load order: catalog, user catalog, machine-local overlay, environment, and
  the resolution of runtime programs and of paths beside the file that holds them.

  - `ParsedCatalog` is the first step of a load kept (what `parse_config` makes of a text, before
    any layer), and `Config::load_parsed` is the second: a caller that has parsed a text for its
    own use (the read-back of an edit) loads from that parse, and the result is `load_text` of the
    text.

- `config_edit`: Optimistic catalog edits: stage, validate, publish atomically.
  `config_edit::archive` writes the two tables of one row, and only that row, into the file's own
  bytes: `[models.archive]` and `[models.source]` as sub-tables of a `[[models]]` block, the inline
  spelling of a row in an inline `models` array, and the removal of the archive table. The same
  guard as every byte-preserving edit applies (`survives_a_render`, `restore_framing`), so a file
  the render cannot reproduce is refused with the file untouched. A key no row carries, or two
  rows carrying it, is `ModelNotUnique`.

- `profile_edit`: The text of a typed profile edit.

  - A list of knob edits lifted over the file's own row (`apply`, `lift_all`, `lift_all_with`,
    which takes fields out of the row first, `candidate_text`, on `launch::lift`), the value splice
    and the comment-keeping text rewrite (`PreparedText::rewrite`, `candidate_text`) that leaves
    every other byte of the file as it is.
  - `PreparedText` is the catalog text parsed once (the spanned document the splice reads, the
    editable document and the render check made at the first edit that needs them). Every candidate
    of a list is derived from it by a clone of the document, which is what lets the page price a
    list of options for one parse of the file.
  - A file without `schema` is the v1 form and is refused naming `ib migrate`. Nothing here writes
    a file — `ib profile set` (`cli::profile`), the desktop preview (`desktop::preview`) and the
    product service's `ProductAction::ApplyProfileEdits` are its doors, with the checks a writer
    makes before it writes (`require_schema_2`, `require_effect`) and the name of a catalog text a
    preview was made from (`catalog_revision`).
  - The images switch writes through two more editors of the same file (`with_args_kept`: the
    row's `args` with the tokens that leave taken out as a lift takes them and the ones that join
    appended, and `with_text_key`: one text key of the row, as `mmproj`), so a row written by hand
    is switched in place.

- `runtime_modes`: Runtime-mode profiles for backends that change mode by restarting: the built-in
  tables (`ModeProfile` rows, Rust consts) and the rows a catalog declares as data
  (`config::ModeRow`), read together as one `Mode` of either source. So a mode's launch is built the
  same way from a table of this build and from a table of the file (`rows`, `profile_mode_launch`,
  `applicable_mode_names`). Its `overlay` submodule is the typed form of a mode row (`ModeOverlay`:
  the `reasoning` and `sampling` of the typed profile) and the home of the `sampling.preset` names,
  `<profile>-<mode>`, which expand from the mode tables of the built-ins and of the profile a row
  names.

- `model_slots`: Parallel-slot facts of a catalog entry, read from its launch arguments.

- `electricity`: Raw request electricity evidence. Prices are applied by `energy`, not by the view.

- `raw_logs`: The bounded store of a child's raw output.

- `gpu_lease`: Bookkeeping for clients that borrow the GPU. Pure.

- `hibernation_policy`: The opt-in, machine-local hibernation preferences.

- `control_http`: Request framing for the one-request-per-socket control API.

- `last_model`: The last-model file and the decision of what a restarted daemon loads first.
  `unloaded` is the mark beside it that an owner's `/unload` leaves and the start of any model
  removes; only an idle daemon's `load_last_model` resume reads it.

- `protocol`: The control API contract: request bodies, `StatusDto` and `ModelsDto`, the bodies of
  `/gpu`, `/host`, `/logs`, `/runtime`, `/stats` and `/context-probe`, the policy and the cache
  usage inside `hibernation`, the keys the control plane adds to `/telemetry`, what a status warns
  of, the error, `ControlClient`.

  - `protocol::routing` is the routing view the public inference port reads: `RoutingView`, one
    `RoutingModel` per routable model.
  - A `RoutingModel` holds its key, its aliases, the id its server reports it under, and the roles
    that resolve to it — each a name and the mode it asks for.
  - It also holds the mode names its launch can apply and the mode of its running launch, private
    to the view like the pool token (R-7 refuses a role mode the row cannot apply, and no public
    row names a mode).
  - And it holds the context it states, the launch's slot facts
    `parallel_slots`/`slot_context`/`effective_slots`/`slot_policy`, the pin, the catalog's pool
    token `worker_pool_tag` — private to the view and never a key of a public row — and the loaded
    and default markers.
  - The second the catalog was loaded (`created`). The port also publishes the allowlisted
    `PublicModelRow`, **derived** by `RoutingModel::public`, never written field by field.
  - Its nineteen keys: the id, `object`, `created`, `owned_by`, `engine` — the backend kind —,
    `loaded`, the key, the context and its two mirrors `context_length` and `meta.n_ctx`, the
    aliases, the roles, the four slot facts, `worker_pool`, `slot_admission` and `vision`.
  - `worker_pool` is derived by `RoutingModel::is_worker_pool` from the pool token **and** a stated
    count of at least two slots (R-10).
  - `slot_admission` is derived by `RoutingModel::slot_admission` from the same facts and the
    backend's `pin` declaration. Its values: `pinned` only where the `pin` declaration meets a
    **stated** `parallel_slots` of two or more, `count` for every other launch with a count (a
    stated one, the engine's own default, or a backend with no `pin`), `emulated` for a pool the
    gateway's quota stands in for, `unbounded` for a launch that names no count (R-9).
  - `vision` is the `/models` row's word for whether the default launch reads images (`true`,
    `false`, or `null` for an engine that decides by the model).
  - And no field a catalog's private key could be written into.
  - `RoutingView::resolve` (over `RoutingView::named`) and `RoutingView::loaded` are the two reads
    the routing path uses, and `RoutingView::never_published` is the one state of the gateway's
    cache whose reader waits on the host at all (`inference_gateway::routing::read_list_view`).
  - `protocol::gateway` is the `GatewayCode` words of the public port's refusals, one variant per
    word, and the only place a `code` of that port is named, and the `GatewayDto` of the local read
    `GET /gateway` (address, port, auth mode, LAN exposure — never the token).
  - `protocol::request_telemetry` is the `request_telemetry` key of `GET /status`: the loaded
    model, the engine's declared `source` or the `gap` (`code` and `reason`) that says why it has
    none, and the public port's own counts of the requests it proxied to the model
    (`GatewayRequestsDto`).
  - `protocol::role_usage` is the body of `GET /gateway/usage`: the requests of the current
    **local day** by the name a client sent as `model` (`requests`) and the same counts since the
    port was built (`requests_total`). And the routed switches — `today`, `since_start`, `refused`,
    `refused_since_start` and `last` (the moment, the pair the endpoint moved between and the name
    that asked). Every key is optional and defaults, and a name with no request is absent from the
    map, never a zero.
  - `protocol::preflight` is the path the readers name for the typed `preflight_facts` object a
    reply of `POST /switch` carries when the memory preflight had something to say, the same object
    the `preflight_warning` event of the log carries. The type is the module `preflight_facts`
    (L0), re-exported here, because the event log writes it and `telemetry` is a foundation module
    that cannot use `protocol`.
  - Its keys: the model key and the MiB figures of that check, the same **keys** on the success
    that warned, on the `200` of the request that overrode a block and on the `409` that refused.
    The figures of each are the measuring of the request that answers, and an override is a second
    request that reads the machine again. They are read leniently (`from_object`) so a body this
    build cannot read keeps its words.

### L2

- `backends`: One adapter per backend (`build_command`) and the registry `adapter(kind)` that
  reaches it; shared builder steps in `backends/common.rs`. What the adapters also say or do:

  - vLLM's is a type that also says what it does with a preset, llama.cpp's a type that also says
    what it drops of each source.
  - Strata selects its separate Inkling 2 Mini component for rows marked `--inkling`
    (`backends/strata_inkling`, installed and prepared by `product/service/strata_inkling`), and
    selects `backends::strata_qwen4` for Qwen4 and `backends::strata_glimmer` for rows with
    `--glimmer-tokenizer` (Muse Glimmer). `backends::strata_component` finds the folder of such a
    component, `backends::strata_vision` writes the picture reader's arguments for both.
  - `product::service::strata_component` holds the pins of the Qwen4 and Muse components, installs
    one when a model needs it and restores the ones the catalog needs after an install of Strata;
    `product::service::strata_glimmer` has the Muse engine write its tokenizer.
  - A model this release has no recipe for goes to the installed Strata's own setup:
    `product::service::strata_setup` runs `strata_setup.py` with the runtime's Python, which
    recognises the file by Strata's own tables, lets `setup.py` prepare it and records the start
    configuration in `<models>/<key>.prepared/strata/start.json`. The row carries
    `--strata-setup <that file>`, and `backends::strata_setup` starts it through
    `strata_setup_adapter.py` with the product's address, context and sampling. So a model a newer
    Strata brings needs no release of this product. After an update the setups of the catalog are
    made again, and the engines for Qwen4 and Muse come from that Strata itself
    (`strata_shape.py`).
  - `product::service::strata_qwen4` prepares the
    native tokenizer on demand; `product::service::strata_qwen4_main` converts the tier once for
    that engine, with the installed Control's own converter, and
    `backends::strata_qwen4` refuses a start whose conversion is not there.
    `product::service::strata_qwen4_gguf` checks two-shard GGUF
    geometry and prepares each fine-tune under its source digest using the published converter and
    packer.
  - `product::pairs::strata_ple` selects the lookup table from the card and host memory before
    ranking or downloading the pack.
  - NInfer's reads the installed CLI schema (`backends/ninfer/current.rs`) to distinguish
    byte-based pools from older token-based pools and supplies the launch's request-log hook.
    FreeToken's a type that fills in the host's GPU. Edge0's a type that runs `edge0-infer serve`
    and passes its `--model-option` and `--strata-arg` words on as written.
  - The optional telemetry hook of an adapter (`prepare_telemetry`, NInfer's request log in
    `backends/ninfer/telemetry.rs`) prepares the files a launch names just before it is spawned.
  - `builds` reads the feature rules against each installed engine on its own thread after a
    catalog load: one pass at a time, bounded probes, never under a lock, never waited for by a
    reload.
  - The rules of llama.cpp read the program and the shared libraries beside it, `ProgramContains`,
    and call a feature absent only from a file that holds the option parser. Strata's read its
    checkout, the five serializer sources by digest (`SourceHashes`) and the version in
    `engine/BUILD.json` (`JsonField`).
  - The staged-capture qualification of `prompt_cache` evaluates the same declarations through
    `builds::evaluate`, from files alone and at the launch decoration, so that its decision is the
    one the rules make: only a checkout whose five sources are the pinned ones qualifies, whatever
    its version, and a checkout the rules cannot read does not. A version outside the ones Strata
    was tried with is an `Untested` build, a warning.
  - An adapter renders a row with `EngineAdapter::render(&RenderInput)`: the row's typed profile,
    its raw arguments and what every launch reads. Every adapter renders the typed knobs in the
    order of its spec before the raw tail.
  - llama.cpp runs both through the same drops of the preset and the mode. NInfer keeps
    `--max-context` and `--kv-capacity` in the prefix, the pool being the ceiling when unset.
  - Strata and PolyStrata put them first in the policy, where `typed_launch_sources` has the typed
    knobs, the row's arguments, the preset's and the request's go through the one option parser,
    the last word counting.
  - Strata hoists `--expert-profile-kind` and its vision paths out of the policy as it always did,
    and for a split model whose per-layer token-embedding table is in a later shard adds that shard
    as `--ple-shard`, read from the shards' tensor names by `backends/strata_ple.rs`.
  - `strata_mtp.rs` leaves a Strata row's `--mtp` off the line while its folder is incomplete and
    says afterwards, from the row and the built command (`dropped`), what it left off, which the
    supervisor records as a `draft_layers_unavailable` warning where it installs a launch (once per
    run for each model, folder and problem) and `ib doctor` notes.
  - `strata_own.rs` is Strata upstream's model table for a file a person brought. From the file's
    header: the pack it needs (`iq_pack.py`, with `--compat-bf16` for a file that is not a
    GSQ-RCO build), the row's arguments and the expert placement of upstream's low-RAM rule, or the
    reason Strata does not run it, which `product::service::strata_own` applies where a model is
    added.
  - A typed knob the engine has no option for is refused by name (`typed_row`). A start argument
    that sets a field the engine reads on the request is refused by
    `backends::common::reject_request_fields`, over the `request_fields` the kind declares —
    vLLM's `thinking_token_budget` — in the row, the preset and the request, in every spelling that
    engine's parser reads (R-13).
  - Each adapter also declares where its server program is and how it names its version
    (`EngineAdapter::program`, a `ProgramSpec` of `backends/program.rs`): the file names, whether
    the program is a native executable or the interpreter of a Python environment, which folder an
    adopted registration keeps as its runtime directory, and how a version is read.
  - A version is read like this: llama.cpp's `version: 6871 (…)` line reads as `b6871`, and
    `version: 1.0.0-dev (build 12359, …)` as `b12359`; the other engines leave it unread.
    `product::locate_runtime` reads it.
  - `backends::managed` names the options a launch sets itself — where the engine listens, the
    memory (the knob whose row key is the context) and the model file — from the spec's data, and
    refuses them when a row's raw arguments are typed (the preview) or saved
    (`product::catalog::edit_model`), never at a start. So a catalog written by hand keeps
    starting.
  - `backends::builds::options` says whether the option parser of an installed engine has the long
    options typed raw arguments name, from the files its option feature rules read (the program,
    the libraries they name, the parser marker; no process), and the preview refuses one it does
    not have (`PreviewError::UnknownOption`); files that do not hold the parser say nothing.
  - `backends::llama_template` gives a Mistral 5 Nano file with a stand-in chat template the one
    llama.cpp ships for the model.
  - `backends::llama_retired` holds the `llama-server` options upstream removed: the llama.cpp
    adapter refuses `--no-mmap`, `--mmap`, `--mlock` and `--direct-io` in the row, the preset and
    the request at render (`LaunchError::RemovedOption`, which names the `--load-mode` value that
    replaces it, before anything is stopped), and leaves out `--defrag-thold` with a note.
  - `backends::vllm_tools` holds vLLM's tool-call parsers that need a token of the model's
    tokenizer (`mistral`: `[TOOL_CALLS]`; legacy Llama JSON parsers: `<|python_tag|>`; the
    installed 0.34 Llama parser accepts bare JSON, identified in the package directories that
    `backends::python_environment` also supplies to the engine version reader).
  - The parsers are read from a local model folder's `tokenizer.json` and `tokenizer_config.json`
    without starting anything. The vLLM adapter leaves its own parser out when the token is
    certainly missing, and refuses one the row or the request names (`LaunchError::ToolParserToken`),
    because vLLM 0.32 and newer build the parser at the start and stop there.

- `launcher`: Resolves a request into a `LaunchPlan` through the adapter and validates it.

  - `launcher/inspect.rs` runs the completeness check an engine declares, Edge0's `edge0-infer
    inspect --json`, as an owned child before the running model is stopped, and refuses a folder its
    report names a missing file of.
  - `launcher/reader_template.rs` is the picture reader of Edge0, which `edge0-infer serve` has no
    word for and whose engine reads a picture only when its launch template holds a `vision`
    object.
  - `check`, in `validate_launch`, refuses a start that states images (`--strata-arg --vision`)
    when the install has no reader program (`edge0-strata/build/strata-vision`, `.exe` on Windows)
    or the row's `mmproj` file is not there. And for every start of such an install it reads and
    parses the templates `apply` will edit, so that a template that cannot be used refuses the
    start before the running model stops.
  - `missing_program` is the same judgement of the reader program for the images switch of
    `product::service::vision`, and the one reading of "the row states images" is
    `launch::vision::states_images` over `launch::argv::wrapper_words`, shared by the launch, this
    module and the product's edit.
  - `apply`, called by the supervisor's `spawn_backend_process` under the Supervisor lock of the
    start and by `ib launch`, never by a preview, writes that object (or takes the key out again)
    into every template the engine declares, atomically, keeping the other keys and their order. It
    writes only for an install below the product's `runtimes` folder whose launch states no
    `--strata-dir` (for another install that states images it says in one line on standard error
    that it left the template alone).
  - `launcher/preflight.rs` judges a plan against the memory of the machine: a warning, a block, or
    nothing. Its `read_memory` is the one measuring of the card, the host and the device memory of
    the outgoing model's whole family — its process group and every descendant, wherever the
    descendant's own group is (`platform::process::in_family`). Every caller of the GPU probe
    shares that measuring — the daemon's preflight, `ib doctor`, and the desktop's profile preview,
    which counts the running model's holding as coming free.
  - Its `LaunchFacts` is the **one** way the estimate of a launch is filled: the plan's KV
    footprint, the cache types that plan states (`launch::kv_precision`), the dimensions of the
    model's cache (`KvShape`, from the file's metadata, which the caller that holds no lock read
    and hands in with `with_shape`).
  - The projector its card holds is weighed by `projector_bytes` (the `mmproj` of the command,
    `artifact_bytes` of it, and `Unknown` when the file is not there or the path is relative, which
    stops the estimate and refuses nothing).
  - `LaunchPlan::judgeable_artifacts` returns the `JudgedFiles` a caller that judges a launch weighs
    and reads in one go (the judged weights beside that projector and the cache dimensions), and
    `LaunchPlan::preflight_shaped` takes them; `LaunchPlan::estimate_facts` is the plan's own, so
    the row, the preflight and the preview read one plan the same way.
  - `launcher/fit.rs` answers the same question for one row of the model list in two steps.
    `launch_figures` works the estimate and the parts of it out of the default launch's plan when
    the supervisor builds the row.
  - The parts it works out: the plan's own `kv_footprint`, its cache types over the dimensions of
    the model file and its projector as one `LaunchFacts`, the preflight's gate
    `weights_on_the_card`.
  - The verdict's card total is weights, the cache, projector and allowance, and a projector the
    daemon could not weigh, or a cache it could not size, leaves the row `unknown` where the block
    rule on its weights still speaks.
  - `row_fit` compares those parts with the card the plane published (`row_memory`, which reads the
    board through `MemoryReading` and `MemoryFacts::of`, the preflight's own free-after
    arithmetic, and the block rule `MemoryFacts::exceeded_by`).
  - A resident launch gets the preflight's verdict for the same plan and machine; a launch that
    offloads gets the fit's own rule, which the preflight does not judge; and every engine
    declares its **fit rule** as data (`backend_kind::fit_rules`, read as `capabilities().fit`) so
    that `launcher::fit::rules` dispatches on that data and no call site branches on the kind.
  - The Pack rule (Strata, PolyStrata) and its files: `launcher/fit/pack.rs`, its flags read by
    `launcher/fit/flags.rs` and its draft head weighed by `launcher/fit/draft.rs`, a reserve below
    the setup's floor noted by `launcher/fit/screen_reserve.rs`.
  - The one reserve of system memory every fit keeps, 4 GiB or 5 % of the memory, is in
    `launcher/fit/ram_margin.rs`, which the recommendation and the Hugging Face fit keep too.
  - The Pack rule places the dense part, the `--kv-resident` window, the `--vram-reserve-mib`
    reserve, the projector, the MTP draft head and the allowance on the card and the routed experts
    in the engine's `--expert-cache` or in system memory (the resident arena by default, the file
    cache under `--mmap-experts` and `--resident-experts`). It is judged by what the model file's
    tensor-info says they cost, with the per-layer token-embedding table in `--ple-io`'s place and
    never on the card (every flag is quoted from the engines' help beside its constant in
    `backend_kind/fit_rules.rs`).
  - The Share rule (vLLM) takes `--gpu-memory-utilization` of the card (0.9 stated by no row) and
    asks whether the weights (the one weight format of the directory,
    `model_file/directory_weights.rs`), cache, allowance and projector live inside it, with
    `--cpu-offload-gb` in system memory.
  - The Stream rule (FreeToken) reads `--gpu` as a device index and judges the row as a resident
    launch only while it states no knob that moves weights, and states no cache for a directory
    artifact.
  - The Folder rule (Edge0; `launcher/fit/folder.rs`) is the Pack arithmetic over the files of a
    released model folder, weighed, with the engine's placement words read out of the launcher's
    wrapper option (`--strata-arg`) and the model options (`du=`, `ple-io=`); the pair recommendation
    judges a folder that states its floor as a split model too.
  - `launcher::preflight::LaunchFacts` is the one reader of a plan for all of them: it grows the
    flags the engine's rule names (a knob field through `command_states`, a flag that is no knob
    through `launch::argv`, an abbreviation left unread), the weight split and the **per-launch**
    answer to "are the weights on the card". And `launch::estimate::EstimateInput` takes that
    answer in place of the engine's `weights_in_vram`.
  - The preflight's own gates (`weights_on_the_card`, `judged_weights_bytes`, `LaunchPlan::verdict`)
    keep the engine's answer and judge no launch of the four new engines, which is the documented
    divergence between the preflight and the row's verdict
    (`launcher::fit_tests::the_preflight_judges_no_new_engine_launch_and_the_fit_judges_it_on_every_machine`).
  - `unknown` stands for every input the machine did not report, an unreadable holding included, a
    placement flag the plan does not state and an expert cache stated as a count; `build_command`
    is the built command of a `Preview` plan, so there is one path from a request to a command.
  - `ib dry-run`, `ib health` and `ib doctor` read the plan itself (`ib dry-run --effective` also
    decorates it with what needs no daemon and applies the physical stage); the approval sidecar
    and each context-probe case resolve one with their own role.
  - `LaunchPlan::judge_model_file` (`launcher/plan/file_facts.rs`) is the one place that reads the
    model file for the rules that need a fact of it: it reads the GGUF artifact the plan names as
    far as `launch::file_rules::wants` says and records the findings on the plan.
  - `read_metadata` is the same artifact's key/value table alone (`Want::Metadata`), for a caller
    that wants a fact of the file that is no rule's (the switch's check and `ib doctor` read the
    cache dimensions so), and `judge_and_read_model_file` is both in **one** read, for the desktop
    preview's ceiling of the row (`launch::max_context`) and its cache dimensions.
  - All read a file, so only callers that hold no lock call them, `ib doctor`, `ib dry-run` (also
    `--effective`), `ib launch`, the switch's check and the desktop preview, which print the
    findings as `note:` lines. The daemon resolves its plans under the Supervisor lock and never
    reads the file there for its start paths, so R-02 and R-10 are not evaluated on them.
  - The one read the `/models` row build makes is of a row's **artifact**:
    `supervisor::kv_shapes::ShapeMemo` reads it once per version of it (keyed on `model_dir` joined
    with the row's `file`, stamped by its size and modification time) and remembers the three
    figures of it together. The cache dimensions of its key/value table, the bytes of its tensors
    split into the dense part, the routed experts and the per-layer table (`Want::TensorWeights`,
    summed over every shard of a split GGUF by `gguf::weights_of_shards`: no partial sum, and no
    split for a file that states `<arch>.expert_count` experts and holds none).
  - A directory artifact's weight files of its one format (`directory_weights`), and its size on
    disk (`model_profile::artifact_bytes`, the walk of a directory artifact, which also stamps the
    artifact: the newest modification time of every file the walk reaches) — a failure included.
  - So the rows of the list state the figure the switch and the preview do, the row's
    `artifact_bytes` is published for every engine whose artifact is local, and a directory costs
    one pass per version of it and not one per availability epoch.
  - The first read of a version is not made under the lock: the control plane's publish asks the
    supervisor which artifacts a rebuild would read (`Supervisor::kv_shape_reads`, the artifact of
    every row as the build names it, nothing when the cached list is current). It reads them with
    the Supervisor lock released (`KvShapeReads::run`: every shard of a split GGUF, the weight
    split, the walk of a directory artifact) and takes the lock to build, which finds every figure
    in the memo. An artifact replaced between the two locks is still read by the build, once. Its
    own lock is never held across the read (rule 2).
  - `LaunchPlan::from_built` is how every start and restart enters with a command built earlier.
    And `LaunchPlan::decorate` (`launcher/decorate.rs`) applies what a start adds to or strips from
    it (staging transport, conversation slot path, metrics flag, slot-cache options, stage
    directory), always from the built command. `LaunchPlan::physical` is the last stage, which
    gives the engine behind the gateway its private port.
  - The model history's profile id is computed from the plan's built command, and the prompt
    cache's identity (`cache_identity`) from its decorated one; the cache is prepared with the
    plan's facts (the slot-save directory and whether the launch runs one slot) instead of reading
    the arguments again.
  - `identity_diff` names the profile and cache ids of two plans, which is how an edit shows
    whether it starts a new speed history.

- `model_profile`: The fingerprint of an effective launch, used by the history and the caches.

- `model_history`: Measured performance per launch profile, persisted.

  - `model_history/wire.rs` turns its views into the types of `protocol::history`.
  - `model_history/import.rs` is the pure fold of a schema 1 history into the profiles of the
    current launches (pooling by model and label, every sum conserved).
  - `model_history/import_files.rs` reads that history as the daemon reads its own, renders the
    result and creates it as a new private file under the writer lock of the history.
  - `model_history/paths.rs` names the history file and its lock for the daemon and the import
    alike.

- `active_energy`: The energy used while the model worked on a request.

- `energy`: CPU-package and GPU-board energy over time, while the daemon runs; the tariff
  timeline; prices applied here.

  - `meter` turns two sensor readings into one tick.
  - `buckets` holds the rows (10 s for two hours in memory, one minute for the UTC day).
  - `store` keeps one file per UTC day below `<log dir>/telemetry/energy/` (minutes for 35 days,
    then hours for ten years) with the writer lock.
  - `trust` decides whether the wall clock may drive that retention.
  - `watch` tells a jumped wall clock from the boot clock (`platform::boot`: `CLOCK_BOOTTIME` on
    Linux and `GetTickCount64` on Windows, both of which count a suspend).
  - A per-run budget bounds what retention consumes by the days that really passed (a clock set
    ahead deletes and rolls up nothing).
  - `query` buckets and prices a range for `GET /energy/history`.
  - `tariff` is the price validators, the timeline rules and `tariff.json`.
  - `rate` is the cost per million answer tokens the picker and the session line used to compute.

- `doctor`: `ib doctor`: checks a catalog against this machine.

  - `doctor::telemetry` words the one `request_telemetry=` line of each catalog row in the
    inventory from the kind's telemetry declaration: `engine` with its source, or `gateway_only`
    with the reason code and sentence.
  - Its `note:` lines are the non-blocking findings: a preset argument a backend ignores, a variant
    the runtime directory contradicts, the memory preflight's warning, the served-model-ids a family
    shares, and the rules that need a fact of the model file.
  - `file_rule_notes` resolves the row's `Preview` plan and has `LaunchPlan::judge_model_file` read
    its GGUF artifact through the bounded `model_file::gguf` reader, only when a rule could fire on
    that launch and only in a run that keeps its notes, so the product service's report reads no
    file.
  - A note is never a refusal, and a file whose facts cannot be read makes none.
  - An archived row is skipped by every check that would look at its weights — no inventory line, no
    launch to build, no missing-artifact complaint, no worker-pool requirement — and the summary
    counts what it skipped with `archived=N`, printed only when the catalog has a card. So the
    report of a catalog that never archived one is byte for byte the report it always was.
  - A role that names a card is one `note:` line naming the role and the row, never a refusal, and
    the missing file of a row that is **not** archived stays the error it was
    (`docs/operation.md#archiving-a-model-card`).

- `gpu`: The GPU collector, the wait for device memory to return, the `nvidia-smi` helper.

  - `gpu::query_ladder` asks the board and inventory queries from the fullest down and keeps a
    shorter board query only once it answered.
  - `gpu::lease_holder` marks the board's processes that are a GPU-lease holder's process or its
    descendants (the parent chain from `platform::process::parent`, bounded, behind a seam a test
    writes the tree for), so a borrower's children are its loan.
  - `gpu::model_share` attributes the running model's share of the card and of system memory into
    the board (the host's per-process figure, else the rise of the launch's load against the
    supervisor's baseline, checked against the launch's estimate, else that estimate), which
    `launcher::fit::board_holding` counts as what a switch gives back.

- `host_performance`: Power-profile holds around backend preparation and run. A hold the PC cannot
  give is a start without one under `[settings].performance_hold = "best_effort"` (the default; one
  plain `Degraded` notice, the cause in the log) and a refused start under `"required"`.

- `process_lifecycle`: Spawn and teardown of backend process families. A spawned backend is made a
  likelier victim of the out-of-memory killer (`oom_score_adj` 500,
  `platform::process::set_oom_score_adj`, a failure is an event). Where a systemd user manager is
  reachable, it is moved into a transient scope of its own (`ProcessHost::place_in_scope`,
  `platform::scope`, one `backend_scoped` or `backend_scope_unavailable` event), so that
  `systemd-oomd`, which kills whole cgroups, can pick the engine alone and not the session around it
  (it does not have to: see [Operation](operation.md#what-is-guaranteed-and-what-is-not)).

- `backend_shutdown`: Best-effort HTTP shutdown of a native backend before its group is terminated.

- `pre_start_hook`: Asks a GPU tenant outside Inference Brain to let go before a model starts.

- `prompt_cache`: Save and restore of a llama.cpp slot across a switch.

- `cache_writeback`: A bounded, cancellable durable copy of a captured cache file.

- `conversation_cache`: Bounded persistent snapshots for the native single slot.

  - The request identity is built by taking the body's document **apart**: the object map is moved
    out of the tree and consumed. The canonically sorted text every digest is hashed from is written
    straight from the borrowed value into one reused buffer (`Sorted`, no rebuilt tree, no
    `BTreeMap`), and a string prompt is kept once, not twice.
  - The live context's identity is **shared**: `Active::context` is an `Arc<RequestContext>`, and
    every clone of the live entry — the capture of a predecessor, the retirement into `suspended`,
    the park in `pending_legacy`, the continuation from a request's completion — copies the pointer,
    never the chain and never the kept text. So no clone holds memory the charge does not name.
  - The live context carries the room its identity holds in the gateway's body budget as an
    **opaque** drop token (`Arc<dyn Debug + Send + Sync>`): the archive names no budget type, owns
    no accounting, and the token's `Drop` is the release, at the end of the live context's life —
    replaced, retired into `suspended` with it, or discarded.

- `hibernation`: Inference admission and the idle lifecycle (`Phase`).

  - `fence` (`src/hibernation/fence.rs`) is the routed switch's fence over the same `State`:
    `reserve_switch` and its `SwitchReservation`, the fence-then-drain answer the gateway's drain
    and the host read, the fence's owner token and the fact a writer records under it, and the
    hand-back that applies it.
  - `pause` (`src/hibernation/pause.rs`) is the operator's pause on model loads and the refusals it
    made that are worth telling the owner; the gateway reports them (`inference_gateway::paused_load`).
  - `backend_port` (`src/hibernation/backend_port.rs`) is the loopback port the engine of the
    current launch listens on. A launch writes it with `serve_from` once the old model is gone, and
    the gateway reads it for every forward (`backend_port(public)`, `None` until a launch has
    settled one, then the gateway uses the port derived from the public one).

### L3

- `readiness`: `StartupProgress`, the transition snapshot, the readiness and restore watchers.
  llama.cpp recognises the `server_on_li` listening line and the legacy `llama_server` line before
  publishing readiness.

- `inference_gateway`: The stable loopback inference endpoint with admission.

  - `routing` is the routing module: `routing/view_cache` the routing cache with its publish and
    refresh, `routing/scan` the request's top-level scan (`routing/messages` reads `messages` and
    `input` in it, for the roles and for a picture), `routing/decide` the decision table,
    `routing/loaded` the table of a port whose `gateway_routing` is `loaded`.
  - `routing/vision` is the last step of the decision, which refuses a picture for a model whose
    row says `vision: false` (400 `vision_unavailable`, before anything is forwarded or switched,
    and the `gateway_image_refused` warning).
  - `routing.rs` is the flow of one routed request — the splice of the served id, the admission and
    readiness wait of the request and the identity check of an answer.
  - `switching` is the flow of a routed switch — the fence, the drain, the one host call per round,
    its deadline (`limits.switch_deadline`, whose expiry answers the waiters and leaves the fence
    with the call) and its joiners.
  - The atomic handoff between the leader and the task that carries the attempt, the dwell, the
    backoff and the switch events.
  - `switch_landing` is whether a switch's launch became ready — the answer of the request that
    asked for it, and the watch beside the attempt that writes `gateway_switched` once it is ready,
    or `gateway_switch_failed` and the target's backoff when it ended first.
  - `routing::wake_backoff` holds a wake to the same window: a parked model inside its window is
    not woken (503 `switch_backoff`), and a wait on a wake whose launch ended with nothing in its
    place hears `model_unavailable` and arms the window.
  - `reply` builds every answer of the gateway in its one shape, with the `code` of
    `protocol::gateway` beside the `message`.
  - `routes` names which paths the model has to serve and which the gateway refuses outright.
  - `context` is the pair of values that cross the `GatewayHost` seam for one admitted request —
    the request the host prepares a conversation from, carrying the handle of the body reservation
    its **counted** peak is charged to, and its two reads.
  - `count` is the one pass over the bytes that builds no tree, and `room` is the room taken for
    the counted peak before anything is parsed — and taken **only where the host will build the
    tree**, after its launch and caching decision. What the host hands back is kept until the
    answer has drained and carries the part of the charge that outlives the tree.
  - `budget::parse_cost` is the cost model of that peak: a serde visitor that counts values, array
    elements, object members, key and string bytes and nesting.
  - And the per-node constants — each `size_of` of the real type it stands for plus the slack its
    container's allocation rule allows — turn the count into bytes, in the three parts the
    preparation spends them, and the counted charge of a splice's copy.
  - `auth` is the head check of every request: the bearer token (constant time over the whole
    presented value).
  - The `Host` and `Origin` name rule: bound host, loopback name, `host:port`,
    `gateway_allowed_hosts`, and for a bind beyond the loopback the machine's own interface
    addresses and host name.
  - `auth/lan` is the DNS-rebinding protection: with **exactly one** `Host` value and at most one
    `Origin`, and after a bracketed IPv6 only `:port`.
  - The strip of the gateway's own token before the forward, the rule that a non-loopback bind
    without a token is published nowhere, and the answer of a port whose daemon holds no token: 503
    `gateway_token_unavailable` to **every** request, in token mode, with nothing generated and
    nothing kept.
  - `switch_limit` is the global rate limit of the routed switch: a window of switch-start instants
    and **one operation**, `reserve`, that checks and records under a single lock. A place is a
    guard the attempt keeps when the host moved the endpoint and gives back — by `release` or by
    the guard's `Drop` — when the attempt started nothing; the `Retry-After` rounds up.
  - `model_list` is the port's own answer to `GET /v1/models`, in every phase of the launch and
    from the routing view — the rows derived by `PublicModelRow::of` (nineteen keys, `created` the
    catalog's load second, `loaded` and `vision` among them, one row for each served id). No place
    in the queue asked, no backend dialed, no wait on the lifecycle lock, the backend's own list
    never proxied. And the document of one model under the list: `GET /v1/models/{id}` is that
    row, and nothing below `/v1/models/` is proxied, whatever the method.
  - `relay` carries a backend's answer to the client (the channel body, the drain that keeps the
    request's place on the model to upstream EOF or closes the backend's connection when the client
    left, the frame pass-through).
  - `forward` is the dial to the backend and the two relays' owner — the bundle of what one
    forwarded request holds (the gate's permit, the ledger's slot, the host's prepared
    conversation, the id the answer must name) and the `Completion` that hands the conversation
    back.
  - `slots` is the slot ledger (R-9): the capacity of each endpoint — the count a `pinned` launch
    **states**, the `effective_slots` of a `count` launch (the engine's default included), the
    gateway's quota for an `emulated` pool, capped at the port's connections, and no ledger at all
    for a launch that names no count.
  - The shape its row derives decides what a client's `id_slot` means: only `pinned` honours it as
    a slot and splices the number it chose into a body that named none, `-1`/`null`/absent ask the
    port to choose, and any other value is left to the engine.
  - `count` and `emulated` admit by number, ignore the client's number, and rewrite nothing.
  - The line is entered in the **gate's order**: a place is taken only after
    `RequestPermit::try_start` granted the request its turn. So the ledger numbers no slot for a
    request the gate has not started, the gate's serial native-cache rule never waits on a place
    the ledger holds back, and a request that waits for a slot counts as running in the gate.
  - Inside the line the places stand at the gate's **ticket**, and a grant serves its head, so no
    request waits behind one the gate would have served first. A place is the waiting request's own
    **RAII guard**, given back when its future is dropped (a client gone, a wait outlasted), and a
    ticket is released at the backend's upstream EOF.
  - The ledger is **epoch-ordered**: a claim replaces a ledger only of an older epoch, a same-epoch
    demand that reads the row another way keeps the ledger standing (its held tickets and queued
    places survive). And a claim of an epoch the ledger moved past, or a permit that is no longer
    current, ends at once with the gate's `CancelledByAuthority` (503 `stale_authority`).
  - A full line answers the 503 `slots_full` capacity hint. It is downstream of the gate's
    admission and never a lifecycle authority: it advances no epoch, holds no fence, and its
    counters are the gate's.
  - `bind` resolves the host a listener is bound on and binds it, retrying `EADDRINUSE` for a few
    milliseconds.
  - `counters` is the gateway's own request counter: per served model key it counts the requests
    started (admitted for the model), finished (the backend's answer reached its end), failed (it
    never did, or the status was 500 or above) and in flight (the difference). And, where an
    answer carries an OpenAI `usage` object (a non-stream answer's `usage` member, or the last
    chunk of a stream), the prompt and completion tokens of it, plus the starts of the last hour
    for the windows of the TUI's chart.
  - A `RequestMeter` is one counted request: finishing it settles it as finished and dropping it
    unfinished settles it as failed, so a request that ends on any path leaves the in-flight count.
  - Which requests count: refused **before** admission (the head's 401 and 403, a 413 body, a route
    the port does not speak, a model it has no row for, the gate's 503) is not counted.
  - Admitted and refused **on the way** (its turn, its slot, the preparation of its conversation, a
    connect that failed) is failed once; a backend 4xx answer is finished
    (`docs/control-api.md`, the same rule in `counters`' header).
  - Nothing is buffered for it: a relayed answer is shown to a `UsageTail`, which keeps **at most
    8 KiB of its end** (the last 4 KiB read for the `usage`, twice that between two trims), and the
    answer the verified path already holds whole is read the same way.
  - The starts of the last hour are kept as 61 buckets of one minute each — the current minute and
    the 60 before it — on the counters' own **monotonic** `Instant`, so the windows of the TUI's
    chart never cap, and a step of the system clock moves no count.
  - A window of N minutes is the current minute and the N whole minutes before it (N to N+1
    minutes), and an idle gap of an hour or more starts the buckets again at the new minute.
  - A model's key is copied into the map on its first count, never under the lock afterwards.
  - The counts are published in `request_telemetry` of `GET /status` and are the fallback that
    makes a busy model visible whatever its engine reports.
  - `role_usage` is the port's other count: one leaf that keeps the requests of the current
    **local day** under the name the client sent as `model` — a role name, a key, an alias, a
    served id, and for a request that named none the key the gate admitted it for.
  - And beside the counts since the port was built: the routed switches of the day — how many
    landed, the last one (its moment, the pair it moved between and the name that asked for it) and
    how many the dwell, the per-minute cap or the backoff turned away.
  - It is fed at the same admission as `counters` (`admit_metered`, so a request refused before
    admission is in no count).
  - And at the landing of a switch and at each of the three rule refusals in `switching` — once per
    attempt, for the leader that asked the rule, so the joiners of a refused attempt add none.
  - And it rolls its day on an event **or a read** that lands in a different one, on the wall clock
    and `platform::local_offset` (both injected, which is how the tests fix a midnight, a DST
    shift and a clock step). The clock, the zone and the cut of the name are all taken before the
    leaf, which only bumps counters.
  - The names are the catalog's, cut by `routing::echoed`, so the map is bounded by the catalog and
    holds no free text, but for a port with `gateway_routing = "loaded"`, which counts the cut
    text of a name the catalog has not as well; a map holds at most 256 names and counts the rest
    under one key.
  - Nothing of it is persisted: a restart of the daemon starts the day again. It answers
    `GET /gateway/usage` through the supervisor's read of the leaf.
  - `pinning` writes the slot the ledger named into the body of the one request that asked for
    none — the copy paid for on the async side and made on a blocking thread, the `Content-Length`
    put in step. And it names in the event log, **once per launch** (m5), the body it could not
    write into, forwarding it as the client sent it.

### L4

- `supervisor`: Owns the model process and the approval sidecar; one submodule per responsibility.

  - `request_telemetry` builds the `request_telemetry` key of the status from the running kind's
    declaration and the gateway's counts, and the same module reads the gateway's day leaf into the
    `role_usage` document of `GET /gateway/usage` — one statement under the lifecycle lock, and the
    idle document for a daemon with no public port.
  - `views` builds the routing view the public port routes from, and the daemon publishes it, under
    the lifecycle lock, at every change of what that view describes.
  - The GPU-lease state, the hibernation, admission and conversation state, the performance state
    and the recovery state are structs of their own: `LeaseState` (`supervisor/lease.rs`) held as
    `Supervisor::lease`, `SleepState` (`supervisor/hibernation.rs`) held as `Supervisor::sleep`,
    `PerformanceState` (`supervisor/performance.rs`) held as `Supervisor::performance` and
    `RecoveryState` (`supervisor/recovery.rs`) held as `Supervisor::recovery`.
  - `ShapeMemo` (`supervisor/kv_shapes.rs`) held as `Supervisor::kv_shapes`, the cache dimensions of
    the model files the `/models` rows are sized from, read once per version of a file, ahead of
    the build and without the Supervisor lock (its own lock never held across the read).
  - The history failure they keep is the typed `HistoryErrorState` (`supervisor/history.rs`), not
    the JSON the rows show, and the recovery it records is the domain `RecoveryRecord`
    (`supervisor/recovery.rs`), which `views` turns into the `RecoveryDto` of the wire.
  - `failed_load` reads a launch the gate still waits for before its exit is reaped, and after the
    recovery policy has run parks the fallback in its place when nothing was started, so a launch
    that never became ready does not leave the public port refusing every request.
  - `backend_port` (`supervisor/backend_port.rs`) settles the loopback port an engine listens on
    behind the gateway, after the old model has stopped: the port derived from the public one, else
    the first free port of the 31 after it. Here "free" is a bind with no reuse flag
    (`inference_gateway::bind_exclusively`), and a port is passed over only when a connection to it
    is refused. A port something answers on is refused as it always was. A candidate that is the
    derived backend port of another public port answering on the loopback
    (`inference_gateway::public_port_of`, a second daemon) is not taken either, and a foreign
    listener sees at most two connections per decision, not one per recheck. Windows is unchanged:
    a port that does not bind and is not refused within 250 ms counts as taken.
  - `running_gate` puts the launch gate back on the launch that runs and is ready when it still
    says asleep, waking or loading, and `snapshot_refusal` keeps, for the daemon's life, the launch
    identities whose engine answered that it cannot snapshot a conversation, so a later launch of
    the same command sleeps cold without asking again.
  - The view carries **no row of an archived card**: `GET /v1/models`, the names a request may send
    and the role names of a row all read that one view. So a card is absent from the port and every
    name of it is a name the catalog does not have, while the control API's `GET /models` lists the
    row with `availability="archived"`, `available=false`, `archived_at`, `freed_bytes` and
    `source` (`protocol::models`). Nor does it carry a row that **cannot start as it is set up**
    (`start_refused`: its model and engine are here, and the default launch has no plan or names a
    file that is missing), which `GET /models` still lists.

### L5

- `context_probe`: Context-size estimates and the measured search. `context_probe.rs` keeps the
  manager, its state and the lock order; one submodule per concern:

  - `gguf`: the estimate's five metadata fields, taken from the shared bounded `model_file::gguf`
    reader, and the KV size per token.
  - `estimate`: the estimate and the search order.
  - `scrape`: what is read back from a llama.cpp backend.
  - `runner`: the worker and its cases, the result files.
  - `wire`: the JSON views and the estimate reply.
  - `child`: the case's backend process.

### L6

- `control_plane`: Serial lifecycle commands and the published snapshots that serve reads.

  - `snapshot` is the typed `PublishedSnapshot` a publish fills once and every `GET` route
    serializes its part of. It assembles the `configuration` a `/status` or `/dashboard` read
    attaches, with the path of every file the running catalog came from resolved after the plane's
    lock is let go.
  - `observation` is the pass that writes the backend's slots, the board and the energy into the
    snapshot.
  - `busy` is the refresher's pass: the full refresh when the lifecycle lock is free, and the
    board, the memory and the power alone while a stop or a start holds it.
  - `host_cpu` is the CPU package's meter: the observer's launch energy, and the lifetime totals
    the energy ledger reads (the observer's reading while it is young, the source itself only while
    the observer is stalled).
  - `energy` holds the energy sampler thread, the three energy routes (`POST /energy/tariff` is
    answered without the lifecycle worker) and the already-priced figures written into the model
    rows, the telemetry and the dashboard's `energy`. Its `RateLedger` moves the served
    `models_revision` when a rate or a price changes, as the `FitLedger` does for a verdict.
  - `model_fit` judges every row of the published model list against the board of the same publish.
    The list's cache reads no GPU, and the plane's publish does, so the verdict is written once per
    publish and a read costs a comparison only. It also writes the list's `fit_machine` (the card,
    once; the dashboard serves it a second time beside `gpu`, outside the list a client holds back
    with `models_rev`) and keeps the `FitLedger`. The served `models_revision` is the cache's
    revision plus the passes that changed a verdict or a split, so a client that holds the list
    back with `models_rev` is sent the list again when a verdict changes.

### L7

- `control_protocol`: The routes of the control API.

  - `control_protocol::archived` is the `model_archived` code of a lifecycle refusal. The route's
    `outcome` reads the typed cause of the answer (`ConfigError::ModelArchived`, reached through
    the launch layer's transparent `LaunchError::Config`) and writes the code beside the daemon's
    words, at the `400` that refusal always had. A refusal that is not the catalog's own carries no
    code, and no client branches on the words.

### L8

- `daemon`: The control-socket server, its connection handlers and the performance sampler.

  - `resume` is the start of an idle daemon that loads the remembered model when
    `[settings].load_last_model` is on, and only that model, unless the owner unloaded it. It runs
    as a thread of its own once the control plane is up and the accept loop starts, owned by the
    daemon and joined at its stop, so the daemon's first answer never waits on a keyring read or a
    pre-start hook.
  - The accept loop waits on the listener (`ipc::listener_readable`) for up to 50 ms a turn
    (`ACCEPT_IDLE_WAIT`). A connection ends the wait at once, so a request is accepted when it
    arrives and not at the end of a pause. The shutdown flags and the finished handlers are looked
    at every turn, so a shutdown is seen within 50 ms. A wait that fails, a signal included, sleeps
    its whole 50 ms first, so a turn can last about 100 ms.
  - On Windows the wait is `WSAPoll` on the Winsock `AF_UNIX` listener, compiled and never run.
    Whether the provider reports a waiting client is unknown. A failed call, a poll that never
    reports readiness and one that always does each end at the old latency of up to 50 ms, never
    worse.
  - A wait that says "readable" and is followed by an `accept` that finds nothing is not believed a
    second time in a row (`daemon::idle_turn`). The turn after it sleeps the 50 ms, so the worst
    case is the old latency and never a spin.

### L9

- `app`: `ib app`: the tray app that owns the daemon.

  - `desktop_window` is how the tray opens the desktop window: where the `inference-brain` program
    is (`INFERENCE_BRAIN_DESKTOP_BIN`, the program next to `ib`, `PATH`) and its command line
    (`--attach-only --app-config <the tray's app.toml>`). The tray starts it detached
    (`platform::process::spawn_detached`, a window of the user's own, which may outlive the tray)
    and never links it.
  - `language` and `words` are the language of the tray app's menu and its English and German
    words.
  - `language` reads the `language` key of `ui.toml` beside `app.toml` (the window's setting, which
    the desktop shell owns) and falls back to the session's locale, and cannot use `desktop::prefs`
    because `desktop` sits beside `app` and uses it.
  - `menu` takes the language as a parameter and `words` is the one table of the strings a person
    reads in it.
  - `autostart` is the one writer of the XDG entry (named by the application identifier and marked
    `X-Inference-Brain-Managed=true`; the desktop shell's writer calls it too). It never writes
    through a link, never rewrites or removes a file without the mark, writes nothing from a build
    folder (`Origin`).
  - `ensure_entry` makes the entry when the setting is on and it is missing or stale, at the start
    of a process that owns the daemon, and `shown` says what a menu may claim (on only while the
    entry is in place).
  - `login_entry` reads a file at the entry's name without following a link and says whose it is.

- `tui`: The terminal dashboard. Where the engine's own request figures are missing, the cockpit
  shows the declared reason and the public port's live counts (`tui/cockpit/view/gateway.rs`: the
  SESSION line, the SPEED chart's message and the NOW section), and never says "no requests" while
  the port's count shows activity. While a client holds a GPU lease, the cockpit books the GPU
  processes the daemon marks with `lease_holder` as that client's loan (`tui/cockpit/loans.rs`, the
  same reading as the window's), not as other apps, and when none of the daemon's models is loaded
  NOW says the lease first and the model last asked for apart, as "not loaded".

- `product`: Product services shared by the desktop app and the command line: setup, catalog
  edits, runtime registration, jobs.

  - An added folder is read by what it holds (`product::folder_model`): a folder of one GGUF
    model is that file to a GGUF engine and is refused, naming the file, to an engine that
    reads model folders. "Remove" with its file deletes every member the row owns
    (`service::remove_files`: all shards, the `.prepared` folder its arguments name, the
    download folders left empty).
  - The Hugging Face listing offers a quant split over several files as one model of all its
    parts (`service::hf::splits`), which the window downloads part by part with the first
    part, and the row, last.
  - A repository that is one released model folder (Edge0's) is listed as that folder
    (`service::hf::model_folder`): its members and size, the commit of the listing, whether
    this PC runs it from `pairs::folder_setup` (the shipped candidate's own placement, else
    the Pack rule over the listing's file sizes and the shipped entry's measured floor). It
    also lists what `service::hf::folder_disk` finds of it in the models folder (whole files
    and staged partials, which give `need_bytes`) and the room of that disk, and why the tab
    cannot download it; no file and no quant.
  - It is downloaded whole from the tab by `setup_model_folder`
    (`ProductService::start_folder_setup`, `service::folder_setup`): the driver job of the
    one-button setup makes the plan in its own thread (`service::hf::folder_plan`, which
    reads the hub and the disk and writes nothing). A file the hub keeps in LFS has the
    SHA-256 the hub publishes.
  - A small file the hub keeps in git is held to its listed length and git object id,
    `service::hf::git_blob`, and gives the SHA-256 of exactly those bytes. A `.gguf` or a
    file above 16 MiB with no published SHA-256, a moved commit, a missing file, a model the
    pinned Edge0 does not register and a path no system opens each refuse before a large
    byte. Then `pairs::folder_offer` makes the offer the chain of `pairs::chain` takes it
    for — engine by name first, every file with the plan's digest, a row with no arguments —
    so that the plan is the only new part of the setup.
  - The model rows live in the catalog the service edits, which is the file of the open
    (`paths.catalog`) and afterwards the one its owner binds it to (`ProductService::bind`,
    `service::binding`). The desktop core binds it to the catalog the daemon on the socket
    names, and the user catalog the roles go to. So the snapshot's `paths.catalog`,
    `catalog_state` and `catalog`, the reads, the writes and the supervisor this service
    starts all speak of that one file (`service::actions`, `catalog_path`).
  - A change is **pinned** to the binding it was queued on and its write is refused, to both
    files, if the service has moved or the file is no longer the text the change read
    (`service::binding::Operation`). The role table lives in the **user** catalog
    (`service::roles`; `service::orphan_roles` takes out those of a removed model), which it
    edits one entry's bytes at a time through `config_edit`,
    validates by loading the candidate exactly as the daemon loads it, and publishes
    atomically. The new stamp of that file is what the daemon's refresher watches, so the
    write is its own reload trigger.
  - `service::refusal` turns a refusal of the supervisor into a `ProductError`, and keeps the
    figures of the one refusal that has them (the memory preflight's `409`:
    `ProductError::MemoryPreflightBlocked` holds the typed `PreflightRefusal`, so it cannot
    exist without them) so that a failed job hands the window the daemon's body as its
    `result` (`ProductError::job_result`).
  - `ControlAction::StartModel` carries the `override` of `POST /switch` (the memory
    preflight only) and is written with the daemon's own `SwitchRequest`.
  - `product::configured_runtimes` makes the `[backends.*]` blocks of the effective catalog
    (catalog, user catalog and machine overlay, loaded as the daemon loads them) registered
    runtimes with `ownership: configured`, beside the managed and adopted ones of the state
    file (`service::configured` keeps the snapshot's `runtimes` that way), so every reader
    of the snapshot counts an engine the person configured by hand as installed.
  - `product::engine_version` is the one place that reads the version of an engine already
    on the PC, files first (`ProgramSpec::files`) and a program second (llama.cpp's
    `--version` and FreeToken's package query only, an owned child with a deadline; NInfer
    and vLLM are never started), for those blocks (files only) and for the folder a person
    adopts (`product::locate_runtime`).
  - `service::runtime_ids` keeps the rule that an install or an adoption never writes over
    such a block (`ProductError::ConfiguredRuntimeBlock`).
  - `service::remove_configured` is the entry's own removal (F13): `RemoveRuntime` for an id
    the state file registers nothing for takes the `[backends.<id>]` block out of the
    catalog the service edits, through the same `Operation` (validator on a staging copy,
    atomic write), and never touches a file of the engine — `delete_files` is refused for it
    (`ConfiguredFilesProtected`).
  - The in-use rule is one rule for managed, adopted and configured runtimes alike
    (`ProductService::models_on`), read over the **effective** catalog. A row of the
    catalog, the user catalog or the overlay that runs on it refuses the removal
    (`RuntimeInUse`), its words naming up to five rows and counting the rest, its job
    `result` carrying `runtime_in_use` with `models` and `total` for the window to word in
    English and German.
  - Refused too, each with its own code, are a block the machine overlay pins
    (`ConfiguredRuntimeInOverlay`: the loader refuses an overlay whose catalog block is
    gone, and this service writes one file per change, so the refusal names the file and
    the entry to take out first) and a block the user catalog redefines
    (`ConfiguredRuntimeShadowed`). A candidate that no longer loads as the daemon loads it
    is refused (`ConfiguredRuntimeUnreadable`), and every refusal leaves the file byte for
    byte as it was.
  - `product::fetch` (Z1-1) is the one resumable HTTPS download, shared by the runtime
    installer (`archive::download`, through `fetch::get_file`) and the Hugging Face client
    (`hf::transfer`, which is a `fetch::Source` with the hub's own guard and its disk
    check).
  - Both run the same rounds (`fetch::run`): after a connection that dropped or went silent
    the next round asks for the rest with `Range: bytes=N-` and `If-Range` (the server's
    strong `ETag`, else its `Last-Modified`, from the first answer). A plain `200` or a
    `416` starts the file over, so does a `206` that names another version, and a partial
    nobody vouches for starts over, so two versions of a file are never spliced. The
    version and the size are kept in `<partial>.meta` so that a partial an earlier call left
    is continued only when the server still has that version, while the hub's partial names
    its version in its file name.
  - The deadline is **idle**, the longest a server may stay silent (60 s for a package), and
    there is no total one, so a 0.9 GB package on a slow line finishes while bytes keep
    coming. The partial file is held under an exclusive lock (`fetch::Part`, opened, then
    checked against the name, which is the only guard between two processes) for as long as
    the transfer runs. The size is bounded (the installer's 2 GiB, announced or not).
  - A cancellation is looked for before every chunk of a body, before every round and during
    the pause between two rounds (2 s after a round that moved, doubling after every round
    that moved nothing, four such rounds in a row end the transfer, 256 rounds at most). And
    the refusals are a typed `fetch::FetchError` that each caller words as its own
    (`ArchiveError`, `HfError`). A connection that could not be made keeps its cause
    (`fetch::Reach`: the host name, a refused connection, a timeout, the TLS handshake,
    which is not tried again), and no give-up claims that bytes are kept, because what
    becomes of the partial is the caller's.
  - `product::gguf_py` is a third caller of `fetch::get_file`: it fetches the eleven files
    of llama.cpp's `gguf-py` package (the Python package Strata's preparation tools import)
    at one pinned commit from raw.githubusercontent.com, holds each to the size and SHA-256
    in its table, and renames the staged folder whole into
    `<root>/support/gguf-py-<commit>/gguf-py`. A folder whose files all match is used
    without a request.
  - The runtime installer (`product::archive`) installs a plan of one archive
    (`InstallSource::Archive`), of a pinned Python environment, or of several archives that
    end in one tree (`InstallSource::Archives`, Z1-2, `archive::parts`). The host is judged
    first (`product::glibcxx` reads the `GLIBCXX_*` versions of the system's
    `libstdc++.so.6` from its ELF file without running anything).
  - The parts are downloaded into their entry of the **download cache** below the data root
    (`paths.downloads`, `archive::cache`: the name is the SHA-256 the plan pins, `fetch`'s
    `<partial>.meta` keeps the server's version beside it, and the entry outlives the job).
    The SHA-256 of the whole file is taken against the part's own pin **there**, and only
    the verified file moves into the job's staging directory to be unpacked with the part's
    `dest`, `strip_components` and `include`, and that copy is deleted.
  - A cancelled install keeps its entry and the next install of the same file continues it,
    the complete file of a digest that did not match is deleted, an entry no install has
    touched for 7 days is removed when the next install starts, and `fetch::Part` stays the
    one lock, so two jobs never write one partial. A tar symbolic link is kept on Unix
    exactly when it leads to a place inside the payload (`archive::links` follows links the
    way the system does, refuses an entry that would be written through a link that leaves
    the payload and checks every link of the finished tree again; Windows refuses every
    one).
  - And a list of checks runs against the staged tree before anything is published.
    `ProductService::install_runtime` then publishes it and registers it `Managed` with
    `runtime_dir` = the version root, or removes the staging directory and registers nothing
    ([backend installers](backend-installers.md#several-archives-in-one-runtime)).
  - A plan of `InstallSource::SourceBuild` (`archive::source_build`, with
    `archive::toolchain`) builds an engine whose makers publish no binary for the system
    (Edge0 and NInfer on Linux). PolyStrata installs the matching release engine and server
    from pinned archives (`recipes::polystrata_linux`).
  - For a source build, the pinned source parts are staged like those of `Archives` into a
    build folder that is never published. The PC's own CMake, Ninja, C++ compiler and CUDA
    Toolkit are judged before a byte is downloaded (the product installs none of them).
  - Each step is one owned run of `cmake` in the job's stage `building` that a cancel or a
    deadline ends together with every compile job `ninja` started in groups of its own
    (`archive::ending`, `platform::process::Escaped`). The service runs such a plan only
    when it equals the plan the recipe makes for this PC now (`service::source_plan`), and
    only the plan's outputs become the runtime ([backend
    installers](backend-installers.md#engines-built-from-source-on-linux)).
  - The Hugging Face model client is `service::hf` (`hf.rs` and
    `hf/{search,files,download,transfer,publish,register,claim,answer,text}.rs`).
    `SearchModels` lists repositories with each one's files, quant, size, licence and the
    SHA-256 the hub publishes, and the quant the machine's inventory fits with the stated
    reason.
  - `DownloadModel` stages the bytes, resumes a dropped connection with a `Range`, verifies
    the digest the hub publishes, and publishes the file into the product's models folder —
    never the catalog unless the action carries `add`. That row is the row of a flow that
    told the person the file would be added, which `hf::register` writes through the same
    pinned binding as `RegisterModel` once the file is in place, after checking the engine,
    the key and the row itself before a byte is asked.
  - It numbers a name the daemon has in use by then (a key, alias, served id or role name of
    the catalog loaded as the daemon loads it, the user catalog included) so that no row is
    replaced or shadowed. The row is built from the file that arrived (its `quant` from the
    GGUF header, and its `reasoning` capability from the chat template the same bounded
    reader answers: `product::registered_quant`, `product::registered_reasoning`), and it
    reports `added` or `add_error` in the job's result — a row that cannot be written does
    not undo a verified file.
  - The file is never published over an existing name (the models folder is looked at
    **before** the hub is asked, so a file it has is not fetched again and nothing is
    staged for it, and `publish_new` stays the atomic guard for a name that appears in the
    meantime). A target path longer than the system opens is refused at the same door, and
    no partial file survives a cancellation or a wrong digest.
  - Its guard is in `hf::Hub`: HTTPS on a Hugging Face host only, each redirect hop judged
    **before** a request follows it. The optional credential `huggingface-token` is read in
    Rust and sent as a bearer header to `https://huggingface.co` itself and to no other
    host. There is one download of one file at a time (`hf::Downloads`, which also carries
    the bytes each running download still expects to write, and the exclusive lock on the
    partial that `fetch::Part` takes). The disk is asked before the first byte with the
    other downloads' expected bytes counted. And every refusal is worded from the host, the
    status and the hub's own text with the token replaced
    ([operation](operation.md#model-downloads-from-hugging-face)).
  - The diagnostic package (`service::diagnostics`) is the one export of state a person
    hands out. Every part is a `GET` of the control socket, a file of the product's own
    directories (the logs, only when chosen), or the in-process doctor. Each is scrubbed on
    a best-effort basis (`service::scrub`: secret-named fields and keys read by their
    structure, URLs' user info and secret parameters, credential headers, secret shapes,
    the home directory as `~`) before it is packed into one archive written create-only and
    atomically at 0600 to a `.zip` path. The default package is typed data (the
    configuration through an allow-list of keys), it starts and stops nothing, and the logs
    and the control call history are in it only when they were asked for.
  - The strict configuration check answers the window as data too
    (`PreflightReport::issues`, `service::preflight` over `doctor::codes`, PL1): one row per
    model the doctor's verdict names. Each row holds the reason's stable code
    (`executable_missing`, `model_file_missing`, `model_directory_missing`,
    `artifact_missing`, `artifact_not_executable`, `no_model_artifact`, `kernels_not_cached`,
    `kernels_jit_off`, `member_missing`, `worker_pool`, `config`, `other` —
    `LaunchError::code` and `ArtifactError::code`), the file the reason names and the
    daemon's own sentence beside it. So the window words the kind in English and German and
    never reads a sentence. A report that is not the strict verdict answers no rows, and its
    text is shown as it always was.
  - The typed profile edit (`ProductAction::ApplyProfileEdits`, `service::profile_apply`)
    lifts a model row's knob edits through the shared path (`profile_edit::apply`, the lift
    the preview computes) and writes the candidate through the binding like every other
    catalog change. It makes the checks `ib profile set` makes before a write (a schema-1
    catalog is refused naming `ib migrate`, a row the user catalog redefines is refused, the
    candidate is loaded as the daemon loads it). It holds the apply to the revision of the
    preview the person confirmed (`catalog_revision`), and writes nothing for an edit that
    changes nothing. Every refusal leaves the file byte-identical, and a fresh starter
    catalog is written `schema = 2` so that path works out of the box.
  - The engine of one row moves with `ProductAction::SetModelEngine { key, runtime }` (UI8,
    `service::set_engine`): `runtime` names a registered runtime of the snapshot (managed,
    adopted or configured). And the service refuses an unknown row, an unknown runtime, a
    runtime whose program is no executable file (the same check `engine_facts` calls
    health). It also refuses a kind whose support row (`model_formats`) does not name the
    format of the row's artifact, and a row the user catalog redefines (the words
    `ib profile set` answers with, since the candidate loads as the daemon loads it).
  - The write touches only `backend_kind` and `backend_runtime` of that row — the identity
    keys `edit_model` is pinned never to write (`product::catalog::edit_model` drops them) —
    through `config_edit::replace_engine`, which splices the two values where they stand,
    inserts through a render that reproduces the file, and refuses a file it does not
    reproduce. The candidate is loaded as the daemon loads it, and every refusal leaves the
    file byte-identical.
  - The speed history's profile id and the prompt-cache identity digest the backend and the
    runtime's program file (`model_profile::from_launch`), so the old engine's history and
    saved state stay under the old profile and the new engine starts fresh. The result line
    says so.
  - Every row of one runtime moves at once with `ProductAction::MoveModels { from, to }`
    (EN5, `service::move_models`): the rows that run on `from` in the catalog as the daemon
    loads it (an explicit `backend_runtime`, or none and the adapter's default id) are edited
    one after the other on the same text with `config_edit::replace_engine`. So the file is
    validated once and written once through the binding.
  - The refusals of `SetModelEngine` apply to each row (`cannot_read`, `shadowed`) and keep
    that row where it is. The result names `moved`, `kept` (model and code) and `running` (a
    running model takes the engine at its next start; nothing is stopped). And a move where
    no row can go, a `to` that is unknown or whose program is gone, a `from` nothing runs on
    and a move onto itself fail the action with a code (`models_kept` with the list,
    `no_models`, `same_runtime`) and change nothing.
  - `service::prepare_model` (`ProductAction::PrepareModel { pair, runtime }`, identifiers
    only: the steps come from the candidate the service loads, and the runtime must be of
    the candidate's engine) runs those steps, the one action that starts a program of an
    installed runtime. The Python of the runtime (`-E -s`) runs a script that is resolved to
    a file inside the runtime directory just before each start, each argument one argv
    element, all steps in one job log, with the environment less the variables that would
    choose Strata's tool sources (`REMOVED`). A step is done when its made file and its
    `.done` marker exist.
  - A candidate whose steps need llama.cpp's gguf-py gets it through
    `ProductAction::FetchPrepareNeeds { pair }`, which the setup chain queues before the
    model download, so a fetch that fails ends the setup before many gigabytes are taken.
    The preparation checks the folder again and sets `STRATA_GGUF_PY` to it.
  - The model card archive is `service::archiving` (`ProductAction::ArchiveModel`,
    `ArchiveModels`, `UnarchiveModel`): the artifact of a row is its file expanded to every
    shard of a split GGUF and to the whole tree of a directory artifact. The files another
    row that is **not** archived uses **stay**, and the result and the job's words name the
    cards that use them (D1), so archiving a card of a shared file archives the card. The
    write comes first and the deletes after it — `[models.archive]`, plus `[models.source]`
    when the person confirmed an origin, through the byte-preserving `config_edit::archive`,
    on the pinned binding, validator and atomic write of every catalog change, so a
    candidate the loader or the validator refuses leaves the file byte-identical and reaches
    no file.
  - The delete is bounded **lexically** to the catalog's `model_dir` (`inside`: no component
    climbing out, no symlink followed, a link removed as the link, a `file` above
    `model_dir` left and named `outside_model_dir`), and `freed_bytes` counts only bytes it
    deleted (`0` for a shared artifact, an artifact already gone, a path outside).
  - `ArchiveModels { keys }` is the bulk form of D2 for rows whose artifact is **already
    missing** — one write, and a row whose artifact is present is refused to the dialog of
    one card.
  - `UnarchiveModel` takes the table off only when the artifact is there again, every shard
    of a split named in the refusal when it is not, and keeps `[models.source]`.
  - The refusals are typed (`ArchiveError`: `Unknown`, `AlreadyArchived`, `NotArchived`,
    `IsDefault`, `IsFallback`, `IsRunning`, `ArtifactThere`, `ArtifactGone`) behind one
    `ProductError::CardArchive`; the running row is the status the service holds, the same
    fact every other action reads.
  - `hf::register` records the origin of a download that adds a row (`Placed::revision`,
    carried with the repository, the file and the digest the hub published) into the row's
    own `[models.source]`, and a download that adds no row records nothing, and a row the
    person registers by hand states no origin.
  - The hibernation policy the window edits is `ControlAction::SetHibernation`
    (`hibernation_edit` the optional fields, `service::hibernation` the read of
    `GET /hibernation`, the edit put in, the validation the daemon makes and the
    `POST /hibernation`; nothing here writes a file), and `ControlAction::RestartDaemon` is
    refused by the service with `ProductError::RestartNeedsShell`, because only the desktop
    shell owns a daemon to restart.
  - `BackendSupport` (the support matrix of `product::recipes`) carries `request_telemetry`
    for every backend kind (`product::telemetry_support`). The same declaration `GET /status`
    names for the model that runs and `ib doctor` prints per row, from
    `backend_kind::telemetry` (a `source`, or a `gap` with the stable code and the
    sentence), so the window can say of an engine that is installed but idle why it reports
    no speed. A snapshot without the key reads as not stated.
  - `GpuDevice` of the hardware inventory carries, beside the card's name, memory and driver
    text, its compute capability (`compute_cap`, a string such as `12.0` on the wire and a
    `gpu_facts::ComputeCap` in the library; `gpu_facts` also parses the driver text to a
    `DriverVersion`, major and minor).
  - The inventory asks `nvidia-smi` for `name,memory.total,driver_version,compute_cap`. A
    driver that does not know the last column fails the query, and `gpu::inventory_csv` then
    asks again without it (only after an exit status, never after a timeout or a missing
    program). A column that is missing or not a figure (`[N/A]`) reads as `None`, and a
    snapshot from a build before the field reads as `None` too. NVML is not part of the
    inventory (it feeds the live board only), so it is not asked.
  - `recipes::strata_variant(driver, compute_cap)` (Z1-3) is the pure choice of Strata's
    engine build from the two figures, with no network round trip. It chooses by the
    `archs` and `min_driver` of the release feed under the two rules of Strata's own
    `arch_covers` (machine code runs on the same major and an equal or newer minor, PTX on
    its own capability and newer) and its `select_engine` (the package that needs the newer
    driver wins). So: `cuda13` for a driver of 580.65 or newer and a card of 7.5 up to 7.x,
    8.6 up to 8.x or 12.0 and newer, else `cuda12` for a driver of 575.51 or newer and any
    card from 6.0 (8.0, 9.0, 10.x included, through its PTX).
  - Else a `VariantRefusal`: `DriverTooOld` naming 575.51 for a driver below it (checked
    before the capability, so an old driver that cannot report one is told to update), or
    `CardUnsupported` for a card below 6.0; a figure that is `None` is a refusal
    (`DriverUnknown`, `CapabilityUnknown` only when the driver is new enough) and never a
    guess. No card at all is not its case: the ranking already marks Strata
    `Unavailable::NeedsGpu` (`engine_recommendation::rank`).
  - The Strata recipe (`recipes::strata`, Z1-4) is its caller: it applies it to every NVIDIA
    card of the inventory (the older build when they differ, the first refusal when one card
    has no build) and pins the two archives of the build it returns ([Strata on
    Linux](backend-installers.md#strata-on-linux-with-an-nvidia-card)). A PC with no NVIDIA
    card is refused in the recipe's own words (`RecipeError::StrataNeedsNvidia`), and the
    refusals reach the window as `error_code`s (`strata_no_card`, `strata_driver_old`,
    `strata_card_old`, `strata_figures_unknown`).
  - `engine_facts` (`ProductService::engine_facts`) is the Engines screen's reading of the
    registered runtimes, beyond the snapshot: for each, how far it is known (`tested`,
    `untested`, `unverified`), whether its program is still an executable file, and the
    version the recipe pins. How far it is
    known is the daemon's `BuildVerification`, read now from the runtime's files by
    `EngineBuilds::read_now` through a host that starts no program. It is tied to the
    versions this release has tried — the pin of the install recipe,
    `recipes::tested_version`, and the spec's qualified versions — so that a version somebody
    typed when adopting a build is never called tested.
  - For each backend kind, it holds that pin and, where the recipe has no installer but a
    route (`recipes::guided_route`: vLLM on Windows runs in WSL2), the steps of the guided
    setup that can be seen from here. Seen from here are WSL2 from
    `wsl.exe --list --verbose` on Windows, and the GPU from `nvidia-smi` in the selected
    distribution when it is already running; the install and service check remain unverified.
  - `ProductAction::FindInstallPlan` for llama.cpp with no build named chooses the build
    from the hardware inventory the service holds and the libraries of the PC
    (`recipes::llama_build::choose`, a pure function over the cards and
    `recipes::gpu_stack`, which reads files and starts nothing; [Which build is
    installed](backend-installers.md#which-build-is-installed)). And the plan says which
    build and why in `InstallPlan::build` (a kind and a reason code the window words; it is
    output only, and a plan that comes back to `install_runtime` never carries it).
  - The plan's `variant` names the build of the release (`cuda-13.5`) and, through
    `InstallPlan::folder`, the folder of the install (`b12359` for the processor build,
    `b12359-cuda-13.5` for another; the `cuda-13.4` folders of `b11960` still read as the
    CUDA 13 build). So two builds of one release sit beside each other and the one that was
    registered stays as the revision a rollback returns to.
  - Right after the staging, before the publish, an install of such a build asks it which
    devices it can drive (`product::device_check`: `llama-server --list-devices` through the
    builds' probe host, never while a model serves). The desktop core tells the service how
    to ask with `ProductService::set_model_serving`, and a service nobody told assumes a
    model serves. It keeps the answer as `.device-check.json` in the folder, and succeeds
    whatever it says: a GPU build that cannot load its backend runs on the processor without
    a word.
  - `engine_facts::compute` reads that file, the backend libraries in the folder and
    `recipes::choose` over this PC's cards and libraries into the `compute` of each llama.cpp
    build the product installed (where it runs, why not on the card, the build to switch to).
    When that build is the newest revision the registration kept, the offer is the roll back,
    `kept`, since installing a registered folder is refused.
  - Offers of newer, untested versions are listed unless the person turned them off
    (`offer_newer_engines` in `product-state.json`, `ProductService::set_engine_offers`),
    only for a build the product installed, and only from a `ReleaseFeed`. The product has
    two feeds, opened together (`engine_facts::feed::CachedFeeds`): `feed::llama`, which
    offers the build of the newest **stable** llama.cpp release — a `vX.Y.Z` release whose
    only file, `nightly-tag.txt`, names the `bNNNNN` build it stands for; the nightly
    prereleases in between are never offered — and pins every file by the SHA-256 the
    release publishes; and `feed::releases`, which reads the engines that publish release
    files of their own (Basalt, NInfer, Strata, and with `releases::more_sources` PolyStrata,
    Edge0 and the Windows builds of vLLM and FreeToken) and names the newest release upstream
    has, pinned by the digest the release publishes.
  - A feed names the engines it covers (`FeedReads::covers`), and the facts carry that per
    engine (`newer_source` of `EngineBackendFact`). The product's feeds cover llama.cpp and
    the engines whose releases carry what the product installs: Basalt, Strata and PolyStrata
    on both systems, and NInfer, Edge0, vLLM and FreeToken on Windows. For every other engine nothing is looked up, and the window
    says that instead of claiming that a check found nothing newer.
  - `ProductService::check_engine_releases` asks three constants and nothing else:
    `GET https://api.github.com/repos/ggml-org/llama.cpp/releases/latest` (whose answer must
    be `draft: false`, `prerelease: false` and a `v…` tag), the `browser_download_url` of
    that tag file (HTTPS on `github.com`, at most three hops and only to
    `release-assets.githubusercontent.com` or `objects.githubusercontent.com`, every hop
    judged before a byte goes there, the text capped and judged `^b[0-9]{1,7}$`), and
    `GET /repos/ggml-org/llama.cpp/releases/tags/<build>`. The headers are
    `Accept: application/vnd.github+json` and the product's `User-Agent`, with no token and
    no cookie, 4 MiB per JSON answer, 20 s per request, on the crate's `reqwest` blocking
    client over rustls (`service::hf`'s judge-every-hop-first rule, no second TLS setup).
    And every refusal is a typed `feed::FeedError` that names a host, a status or the shape
    that was not there and keeps no body.
  - The release archives of the engines that publish them are read through the same client
    (`engine_facts::feed::github`, the one home of the hosts, the caps and the hops):
    `GET /repos/<owner>/<repo>/releases?per_page=10` for each repository, and for Strata the
    feed of the release (`strata-feed.json`, the file the release publishes beside its
    archives) plus the release that carries the engine package it names — which may be an
    older release than the Control beside it. The digest of every file is the one the
    **release** publishes; a feed that states another digest than the release is refused.
    PolyStrata's server is the source of its tag, for which no digest is published: the check
    downloads it once per newer version from `codeload.github.com` and pins what it read. An
    engine that cannot be read keeps its last answer and hides no other.
  - A newer vLLM or FreeToken is its release's wheels over the packages of the tested lock
    (`recipes::windows_python::release_plan`): each wheel is pinned, and pip fetches what the new
    version asks for beyond the lock from PyPI and PyTorch's index.
  - What a check answers is written atomically (`storage::write_json_atomic`, private) to
    `<data root>/feeds/llama-cpp.json` and `<data root>/feeds/releases.json`
    (`ProductPaths::feeds`), and `CachedLlamaFeed` and `CachedReleasesFeed` read
    **those files** (opened by `platform::fs::open_regular_within`, 1 MiB at most).
    `available()` is whether the recipes install llama.cpp on this system
    (`recipes::llama_installable`), so a fresh install can turn the switch on before any
    check has run. And `newer()` is a comparison of build numbers over it — the document's
    build must be greater than the registration's version **and** greater than the recipe's
    `LLAMA_RELEASE`, and the document must pin a file for the variant of the installed
    build, which `engine_facts::compute::installed` reads from its folder. The release
    archives are compared the same way, part by part (`feed::releases::newer`): the
    version of the release must be greater than the registration's version **and** greater
    than the recipe's pin, and the file must be the one of the build the installed runtime
    runs, which its folder names (`0.1.93-cuda13` is the CUDA 13 build).
  - The plan is `recipes::llama_plan`, the one home of llama.cpp's URL, layout, requirements
    and label that the pinned recipe and the feed both call, with the release, the file
    name, its digest and its size taken from the document. The URL is the recipe's own
    (`recipes::llama_url`), never the one the document records, and the label is the
    recipe's, the window wording the untested state. The engines that publish archives have
    the same shape: `recipes::basalt_release_plan`, `recipes::ninfer_release_plan` and
    `recipes::strata_release_plan` build the plan of a release from the file the release
    published and the recipe's own address (`https://github.com/<owner>/<repo>/releases/
    download/<tag>/<file>`), and the card rule of the PC is not asked again — an offer
    exists only for an engine that is installed on this PC.
  - Strata's newest release may pair a newer Control bundle with the engine package of an older
    release, and that pair is the newest Strata there is. `feed::releases::control_offer` offers it
    as `Control <version>` where the installed engine is the one the document names and the Control
    installed beside it (read from the bundle's own `BUNDLE.json`, 256 KiB at most) is older than
    both the one the feed names and the one this release has tried
    (`recipes::tested_control_version`); the plan installs that Control beside the engine package
    the document already holds.
  - A check runs only while the setting is on, and only when it is asked for: a read of the facts
    starts none, `set_engine_offers(true)` asks for one at once, and so does
    `ProductService::request_release_check`, which the window calls when the Engines screen opens,
    on every click on an engine, when the registered runtimes change and for "Check now"
    (`DesktopCore::check_engine_releases` waits for it with `release_check_idle`). One check runs
    at a time and one more may wait behind it (`service::engines` owns the thread and its handle,
    which ends with the requests), so a burst of requests is two checks. GitHub answers sixty
    unauthenticated requests an hour to one address and a 304 costs one of them, so a check that
    finds nothing new reuses what the last document holds while the newest release has not moved, only
    the engines that are installed are looked up,
    and at most `CHECKS_PER_HOUR` (6) checks start in an hour. The facts carry what the checks came
    to (`EngineFacts::feed`: `checking`, `checked_ms` of the older of the two documents,
    `retry_at_ms` while this hour's share is used up, and the words of the last refusal), so the
    card can say why nothing was looked up.
    The facts read answers from the file it has and never waits for a request, a refused
    check keeps the old document and leaves one line in `logs/engine-releases.log` (the
    llama.cpp feed) or `logs/engine-archives.log` (the release archives), and
    nothing installs without the person's click on the Engines screen. No test process asks
    anything (`platform::paths::is_test_process`), and a test starts a check thread only
    when it hands in its own runner.
  - A file a rule reads is opened only when it is a regular file of at most 4 GiB and is
    never waited for (`platform::fs::open_regular_within`), so a FIFO, a device or a huge
    file at a registered path reads as unknown instead of holding the read. The service
    takes its snapshot lock only to copy the runtimes and the inventory out and holds no
    lock while it reads. Nothing here starts a model, daemon, installer or engine. The
    offers switch (`set_engine_offers`) is written under `state_lock`, not the operation
    lock, so it never waits for an install: every writer of `product-state.json` takes
    `state_lock` around its read-modify-write.
  - `locate_runtime` is the look an adopt dialog asks for
    (`locate_runtime(backend, path, model_serving)`, the window's `locate_runtime` command).
    The person picks an engine's **folder** and the library finds the server program in it
    by what the engine's adapter declares (`backends/program.rs`), searching at most
    `MAX_DEPTH` (3) levels below the folder and `MAX_LISTINGS` (256) directories in all, in
    a fixed order (shallowest, then by path). It answers one `RuntimeCandidate` (program,
    runtime directory, version) per program, at most `MAX_CANDIDATES` (8, then `more`), the
    folder as the system names it (`path`), what the engine's program is (`expects`: a file
    or a Python environment) and the file names it expected.
  - And it says in flags what a bare "none" would hide: `cut` (the search ran out of
    listings before the end of the folder), `blocked` (a file of the program's name is
    there and cannot be used) and `version_held` (a model serves, so no program was run).
  - The runtime directory of a registration is the program's own folder (llama.cpp, NInfer)
    or, for an engine that keeps a checkout beside its Python environment (Strata,
    PolyStrata, FreeToken, and vLLM's console script), the folder that holds the environment
    (`RuntimeDir::EnvironmentHolder`: `<holder>/.venv/bin/python` gives `<holder>`), the
    same wherever in the tree the person picked. It reads only and stays inside the folder:
    a link to a directory is never entered, a native program is offered only when its
    bytes, after links, are inside the folder and the current user may run it (a link out
    is ignored, never run, and said as `blocked`). And the interpreter of a Python
    environment is accepted through its link when `pyvenv.cfg` sits beside its `bin` folder.
  - The one process it starts is the version probe, through the builds' `ProbeHost` (an
    owned child started without a shell, with a deadline and capped output, killed with its
    group; Unix only today, so the version stays empty elsewhere) within a total budget,
    **only for a program whose file name is the one the adapter declares**. That is a native
    program asked for `--version` (`VersionRead::LlamaBuild`), or — for an engine used from
    its checkout, which has no package (Strata) — no process at all: the version string of
    the build record `engine/BUILD.json` (`VersionRead::BuildRecord`, read by the `JsonField`
    rule of the builds' check).
  - Or it is the interpreter of an environment of its own (`pyvenv.cfg` beside its `bin`
    folder) asked in isolated mode for the version of the engine's package
    (`VersionRead::PythonDistribution`,
    `python -I -c "import importlib.metadata as m; print(m.version('<package>'))"`;
    nothing is printed for an environment the package is not installed in) — in a folder
    or as a picked file. Any other file a person picks is
    offered with no version and never started. And the probe never runs while a model
    serves (the builds' `ProbeCtx` question, asked right before each probe; the shell
    answers it from the newest dashboard, `DesktopCore::model_serving`).
  - A picked file is offered when it is a regular file the user may run, and `blocked`
    otherwise. Nothing beside it is looked at.
  - Adopting registers a native program under its canonical target, links included, so that
    whatever looks beside it finds the build's own files. And it registers the interpreter
    of a Python environment under the path it was given with the links of its folders
    resolved and **its own name kept**, so it does not turn into the system's
    (`resolved_program` in `product/service/runtime_actions.rs`; what the engine's adapter
    declares as `Hosting` decides, not the file name). Nothing is created or written.
  - `engine_recommendation` (R2-1) is the first-run choice of an engine, computed here and
    not in the window. `rank::recommend` is a pure function over this machine's facts
    (`machine`: cards with their maker and memory, system memory). The hardware inventory
    lists the cards `nvidia-smi` reports and, on Linux, the AMD and Intel graphics cards the
    kernel serves as files.
  - The kernel's files come from `product::gpu_sysfs`: the `card<N>` entries of
    `platform::machine::sysfs_drm_root`, one per PCI address, whose `vendor` is `0x1002` or
    `0x8086` and whose `class` is a display class. The graphics built into a processor are
    left out — AMD's by the `format_revision` of its `gpu_metrics` header, 2 or more,
    Intel's by the fixed PCI address `0000:00:02.0` — and named from `pci.ids`
    (`platform::machine::pci_ids_paths`), every file bounded by `fs::open_regular_within`,
    nothing started, read once per inventory.
  - And a test names its own `PATH` and tree through `ProductService::open_with_hardware`,
    so no test reads the person's `sysfs`. And the AMD cards a host lists as display
    adapters, `platform::machine::display_adapters`, which on Windows reads the
    `HKLM\HARDWARE\DEVICEMAP\VIDEO` list and each adapter's `Control\Video` key through
    `RegGetValueW` (`platform::windows::display`, read-only, at most 64 entries, each
    adapter once) and is empty elsewhere, are classified by the pure `product::gpu_adapters`.
  - It classifies by vendor `VEN_1002` in any case, and by the graphics of a processor known
    by a name ending in "Graphics" or by dedicated memory below 4 GiB. And cards are left
    out unless `product::processor_graphics` finds no other card and 4 GiB or more of their
    own memory, in which case the inventory lists them and says so: offered, untested, no
    AMD hardware. A card whose name names no other maker is NVIDIA's, and every name that
    reader writes begins with the maker's word. The facts beside `machine` are the support
    rows of `recipes::support_matrix_for`, the registered runtimes, what each kind declares
    (`BackendKind::capabilities().profile`) and measured evidence.
  - The **declared order** comes first: engines that cannot be used here (a system the
    product has no way to run them on, a card of a maker they do not work with) come last
    in the product's order and are never recommended. The others follow by what each
    declares, read against the machine (a mixture-of-experts engine only counts as a
    strength where system memory is at least twice the card's), then by how easy the route
    is.
  - A **measurement** then reorders only the engines it compared, inside the slots they held
    (`evidence::compare`): the evidence is the `[throughput]` of tuning recipes whose status
    is `measured` (`library`, which reads each recipe file on its own, leaves out and names
    the ones that cannot be read, and keeps the result until the directory changes). It is
    taken on a rig of the class of this PC (card memory within a factor of two of this PC's
    largest card and of the other figure it is compared with, the same number of cards,
    system memory within a factor of two for an engine that keeps its weights there, never
    a `cpu` flavour).
  - It is compared **on the same model** only, with the median of the newest build speaking
    for an engine — the build the person gets (the registered version, or the one the
    product installs) when there is a figure for it, else the newest, marked
    `build_differs` — and builds ordered by their numbers only when both names look like
    versions. Engines that share a model form a group, and only the members of a group are
    ordered by their shares of the fastest figure. An engine nobody measured never moves.
  - `ProductService::ranked_snapshot` (the snapshot the window reads, through
    `DesktopCore::product_snapshot` and the product watch) fills
    `ProductSnapshot::engine_ranking`. `snapshot` leaves it empty: only `ranked_snapshot`
    reads the recipes directory for it. The result is codes and figures (`Reason`, split
    into `reasons`, what an engine is built for or was measured at, and `cautions`, what to
    know before choosing it; `InstallRoute`), never a sentence: the window words them.
    Nothing in it starts a process, a download or a model.
  - `pairs` is the recommended **model + engine pair**, computed here beside the engine
    ranking and read into `ProductSnapshot::pairs` by `ProductService::ranked_snapshot`:
    pure, with no process, no hub call and no file written, except `membw` below. The
    curated candidates are `pairs/candidates.toml`, embedded by `pairs::shipped`.
    `pairs/context.toml`, the evidence per model family of how far its memory may be
    stretched, is embedded and parsed once by `pairs::reach` (the types, the match and the
    rules are `launch::context_reach`; an unreadable file is an empty table, which offers no
    extension).
  - `pairs::upgrade` finds the product's row of a prepared candidate that the candidate has
    moved past (a switch its row lacks, a work-folder place it names that is not there),
    which the one button brings up to date under its key instead of counting it as already
    here. A machine adds its own from `<data root>/pairs/*.toml` (`pairs::library`, the
    stamp cache of the recipes; a file that cannot be used is named in `skipped`, and the
    shipped list stays authoritative), and `check` validates them after the parse.
  - `judge` places each candidate on the machine with the daemon's own arithmetic
    (`launch::estimate` over a `KvShape` built from the candidate's header figures, then the
    resident rule of `launcher::fit` against the machine emptied less a comfort reserve).
    Two placements are the recommendation's own: the experts of a mixture-of-experts model
    in system memory, and the processor alone, which is also where a PC whose card holds
    nothing runs a model, with `gpu_layers = 0`. A pack of an engine's own format, Basalt's
    `.basalt` file, states no header and is placed by its stated floor alone:
    `pairs::own_pack` holds the card and the system memory, each less its comfort reserve,
    against it, and its place is `card`, because the engine places the experts itself.
  - `speed` takes the measured figure where a tuning recipe measured the model on a rig of
    this PC's class and placed the way this PC places it (`evidence::measured_for`, then the
    judge on the measured rig). Otherwise it estimates a decoder that waits for memory:
    every token reads the active bytes **and the cache the context it works in has grown to**
    (half the offered context, at most 16384 tokens, sized by the same `launch::kv_size`
    arithmetic over the shape of the candidate's header as the placement is).
  - It reads at the bandwidth of the memory those bytes sit in — the card's **published
    bandwidth by its name** (`pairs/gpus.toml`, embedded by `pairs::gpus`; the class of its
    memory size where the table carries no name, and a rig that states no name at all, as a
    measurement's, has none). It also reads the bandwidth of system memory for the experts
    and the processor, plus a fixed cost of each token.
  - Its constants were **fitted on 16 llama.cpp figures** of one rig (RTX 5090, 2026-11),
    and a measured figure of this PC's class replaces them. A pack is never estimated, only
    measured, and `rank` offers an engine built for one architecture (Basalt's Blackwell,
    compute capability 12.0) only on a PC with a card that reports it
    (`engine_recommendation::Machine::runs`), counting the pair `engine_unavailable`
    elsewhere. It scores quality x speed x context, picks the top, the alternatives by role
    and the pair that is set up by hand, and names why a list is empty (`rank/engines` makes
    the list per engine).
  - The measurements the build ships (`pairs::MEASURED`: twelve recipes measured on one
    32 GB card: five on llama.cpp b11960 CUDA 13.4, four on Strata, Edge0 145B on Linux and
    the two Basalt packs) join the evidence of the engine ranking too.
  - `pairs::usage` (LU1) adds this PC's own use: the product reads the daemon's speed
    history through one read-only entry of `model_history`
    (`model_history::look::read_profiles`: the module's own bounded loader, without the
    writer lock, without making a directory and without writing). And a profile with at
    least 2000 generated tokens over 3 sessions whose catalog row's file matches a candidate
    by name and size on disk becomes an `engine_recommendation::Evidence` of this PC's rate,
    for the **pair** recommendation alone (the engine ranking's evidence stays the tuning
    recipes). The figures are kept in `pairs::Library` and read again only when the history
    file, the catalog file, a registered version, the candidates or the rig moves, because
    the desktop poller asks for the ranked snapshot up to four times a second.
  - `pairs::calibrate` (LC1) reads the measured figures this PC's class accepts for the
    candidates that have one, and keeps only those whose rig is **this PC's own hardware to
    the MiB** (a memory size names no card, so a figure of another card of the same size
    never calibrates). And the median of the surviving measured-to-estimated ratios per
    placement kind — clamped to a factor of two, nothing below two figures — is the factor
    `speed_of` multiplies an **estimate** by before drawing its class. The estimate's
    constants stay pure, a measured candidate keeps its figure, and no figure nobody measured
    is shown as a number.
  - `pairs::prepared` fills the places of a prepared candidate (`{model}`, `{work}`,
    `{extraN}`) into its steps and row arguments: pure text, an unknown placeholder is an
    error.
  - `pairs::vision` decides for a candidate that pins a picture reader
    (`[candidate.projector]`) whether images are on by default.
  - `judge` places the pair twice, the second time with the reader's bytes counted where
    the model runs, and images are on when the two agree (the same place, memory, low-RAM
    mode and cautions) and the disk has room for the reader, else off with the first thing
    that changed (`VisionCost`).
  - `rank` states it as `Pair::vision` and shows an `on` pair as the second run places it,
    and the chain asks it again (`vision::images_on`) before the `SetVision` step of its
    model part, which never fails the setup (`SetupProgress::vision_failed`).
  - `membw` (HW3) is the one part of the pairs tree that is not pure.
    `ProductService::ranked_snapshot` asks it for this PC's own system memory bandwidth,
    which it measures **once per hardware fingerprint** (the operating system and
    architecture, the logical processor count and the system memory in MiB, as the hardware
    inventory states them).
  - It runs on one background thread of its own — never while a model serves, never two at
    a time, never in a test process. `measure` reads a 512 MiB buffer of words in three
    passes with `std::thread::scope` and counts the fastest, and `try_reserve_exact` makes a
    reservation that fails an error, not an abort.
  - It caches `{ fingerprint, gbps, measured_ms }` in
    `<data root>/hardware/memory-bandwidth.json` (atomic, read bounded at 64 KiB), and
    answers `Option<f64>` into `Pools::system_gbps`, which `speed` uses for the processor
    placement and the experts of a mixture of experts in place of the assumed 60 GB/s
    (`SYSTEM_BANDWIDTH_GBPS`, the fallback, and the figure a measurement's rig is estimated
    on). A figure outside 5..=2000 GB/s is said once and written nowhere, a first look while
    a model serves settles nothing, and the snapshot that starts a measurement is computed
    with the fallback while the next one has the figure.
  - The result is codes and figures, never a sentence: the window words them. The
    one-button setup of a pair is `pairs::setup` (the request the window sends, its
    validation against the candidate, and the `SetupDoor` the chain asks of the process it
    runs in). And `pairs::chain` is the state machine: the engine, then the model, then the
    start, each a product action queued through the door and followed to its end, every part
    looking at the facts first so that a second press goes on where the chain stopped. Its
    progress is the typed `SetupProgress` of the driver job, which
    `ProductService::start_pair_setup` (`service::driver`) makes, runs on a thread of its own
    and settles, and which allows one chain at a time.
  - The row of an experts-placement pair states the prompt batch with its placement
    (`pairs::chain::fields_of`: the typed `prefill_chunk = 2048`, which renders as `-b`, and
    `-ub 2048` among the row's arguments, the physical side the typed profile has no field
    for; measured about three times the prompt rate of the default batch with the experts in
    system memory). The judge's arithmetic is unchanged, because `launch::estimate` counts
    the CUDA context and the compute buffers as the fixed `FIXED_MIB` allowance whatever the
    batch, and the larger batch measured 276 to 344 MiB more on the card, well inside it.
  - A Python engine (vLLM, FreeToken) installs from a **hash lock**:
    `python-locks/spec.toml` chooses the version, `scripts/generate-python-locks.py` writes
    the uv lockfiles and the `requirements.txt` that `recipes::python_lock_data` (generated)
    embeds, `recipes::python_lock` reads the pin and the Python range back, and
    `recipes::python_choice` picks an interpreter the wheels exist for. And
    `archive::python_env` makes the environment, runs `pip
    install --require-hashes --no-deps --only-binary=:all:`, makes the console scripts start
    the `python` beside them (`archive::relocate`, so that the environment still works after
    it is moved out of staging) and runs the import check.
  - And the plan registers the program the engine's adapter launches (`bin/vllm`,
    `bin/python`), keeping the output of the tools in the job's log (`archive::job_log`, the
    `log_path` of the job). And it reads a failure back from it into an `InstallFault`
    (`archive::install_fault`) that the failed job carries as `result.error_code` for the
    window to word in two languages ([Pinned Python
    recipes](backend-installers.md#pinned-python-recipes)).
  - `service::sample` is the Test button's request: one chat message through the public
    inference port, sent with the port's bearer token (read from the keyring on the job's
    thread, kept in a zeroing `GatewayKey`, written into the `Authorization` header by
    `backend_http::post_json_bearer` and nowhere else, and sent to no port that runs with
    `gateway_auth = off`). Its refusals become a sentence and a code
    (`ProductError::GatewayRefused`, `job_result`) and never the raw body.
  - Every card of the catalog summary is judged by the add's own rules
    (`product::setup_fault`: a Strata file without its pack, or one Strata does not run; a
    model folder that lacks a member), and the summary lists the files an archive touches,
    every shard and the `<key>.prepared` folders (`product::catalog_files`).
  - **The images switch** (`ProductAction::SetVision`): `product::vision` is its pure half.
    It is the choice of a picture reader — one beside the model must be the model's own by
    its name and its header — by the engine's `prefer` words, `edit_row`, which says what a
    row becomes per `BackendCapabilities::vision`, the offer a model summary carries, and
    the rule of "easily fits" for a row.
  - `product::vision_edit` writes that edit into the catalog text byte for byte.
    `service::vision` is the action (finds the reader in the order the row's own file, the
    chosen file, a pair's pin, a file beside the model, the origin repository's listing;
    fetches it through `service::hf::projector`, verified; checks Strata's `strata-vision`;
    writes the row).
  - And `service::vision::auto` is the default of a model that was just added. "Also delete
    the model file" owns the row's reader too, unless another row names it
    (`service::remove_files`).

- `cli`: The `ib` command line: parsing and dispatch.

  - `cli::migrate` is `ib migrate`, which reads and writes the catalog files of the migration
    through `config_edit`.
  - `cli::profile` is `ib profile set`, which lifts one knob of a row (`launch::lift`), shows the
    command and the two identities before and after, and writes the catalog text it rewrites
    (`profile_edit`) through `config_edit` only with `--write`.
  - `cli::import_history` is `ib import-history`, which derives the profile of each row's default
    launch (`LaunchPlan::history_profile`, the one the daemon files the history under) and has
    `model_history` fold a schema 1 speed history into them, refusing while a daemon runs (it
    answers, or it holds the history's writer lock) or a history is there.

- `desktop`: The desktop shell's core, in the library and beside the tray app and the terminal UI:

  - `core` owns one run: the per-user `app.lock`, or, when the tray app holds it and its daemon
    answers, the place of that tray's window (`start::Seat`, `DesktopCore::window_only`, no lock
    and nothing owned), and the daemon through `app::daemon_child`.
  - The product service is opened **attached** on the catalog the daemon runs:
    `AppConfig::catalog_path`, a relative `config` resolved below `workdir` as the daemon resolves
    it, and the file `configuration.catalog_path` of `GET /status` names whenever a daemon answers.
  - `catalog_link` binds the service to the daemon's own path from every status the poller reads.
    The service makes no catalog of its own accord; a missing one is the snapshot's `catalog_state`
    and the daemon is not started for it. The connection of such a first run is `gone`, never
    `lost` (`poller`: `lost` is for a daemon that answered once or that the core holds).
  - It stays that way until the setup's first write (an engine installed or adopted:
    `dispatch::makes_catalog`) makes the starter catalog at the file of `app.toml` through the door
    when no daemon is in the way (`catalog_link`, `Need::Setup`). The catalog's first model, seen
    by the poller, starts the idle daemon by itself (`idle_start`, the one start `start_daemon`, a
    restart and a model start share, with the quit rules), and so does the start of a model with no
    daemon held (`core::first_run`).
  - Any other action that rewrites the catalog is refused while that file is missing or not this
    user's. It is also refused while a daemon that was not started here names no usable catalog (a
    daemon too old to name it, no catalog file, a relative or dotted path) or has gone, and when
    the daemon has moved off the file the window was showing.
  - The door reads the socket again at every write and pins the job to the file it saw. A role is
    written to the user catalog the daemon names, and refused when it names none.
  - The recommended setup (`DesktopCore::set_up_pair`, the window's `setup_pair` command, and
    `DesktopCore::set_up_model_folder`, the window's `setup_model_folder` command) runs the same
    chain over a model folder of the Hugging Face search under the same one-at-a-time gate:
    `desktop::pair_setup` lends the chain of `product::pairs` its process. Each part is queued
    through `DesktopCore::dispatch`, so it passes the doors of the window's own action (a model
    file that was found is registered by `register_found_model`, behind the same doors, with its
    key numbered inside the catalog write like the download's). The door holds the core weakly, so
    the chain needs no window and does not keep the core, and the daemon it owns, alive past a quit.
  - The `ui.toml` preferences.
  - `placement` is where the window was left: `window.toml` beside `ui.toml`, which the shell
    writes at every close and at the end of a run and applies to a new window while a monitor still
    shows that place.
  - `start_daemon` is for a daemon that is gone. A Quit or Force stop that begins during its start
    stops that daemon too. The window's `daemon_start` command is this call, and its `lease_revoke`
    command is `revoke_lease`, the owner's override that ends every GPU lease.
  - `restart_daemon` is for the new gateway key (`ControlAction::RestartDaemon`), carried out by
    `dispatch` itself on the same start gate. Every precondition is checked first, and a refusal
    leaves the daemon running — an attach-only window, a quitting shell, a missing catalog, a GPU
    lease, a switch, a context probe or an open job of the window (`restart_guard`), and a daemon
    the shell did not start that does not run the catalog of `app.toml` (`CatalogLink::restart_door`).
    Then the daemon is asked to shut down and waited for as a Quit waits, and started again.
  - `credentials` is the `credentials` command: which names the product uses — the Hugging Face
    token and the `@credential:` names of the catalog's models — and whether the operating-system
    store holds each, asked as presence only, so a value never leaves the store's read. A store
    that does not answer ends the asking at its first name.
  - `energy_price` is the two `ui.toml` keys an older window kept its electricity price in, which
    are now only read, once, and validated where they are read: the price is the daemon's tariff —
    `POST /energy/tariff`, the control actions `SetTariff` and `ClearTariff` — and `energy_price`
    is the re-export of its validators `PricePerKwh` and `Currency` from `energy::tariff`.
  - The way out is `quit` with a deadline, and `force_quit`, which any thread can call while a quit
    waits, to bring that wait to its deadline.
  - `start` is the order of a start, so a failure never leaves a daemon without an owner.
  - `catalog_link` settles what a status publishes (`configuration.catalog_path`,
    `user_catalog_path`) into the product service's binding and is the door of every write.
  - `exit` is what a quit and a force stop share.
  - `dispatch` is the allow-list of product actions a window may send.
  - `dashboard` is the poll's answer as the shell reads it.
  - `usage` is the day of the public port as the shell reads it (the typed answer of
    `GET /gateway/usage`, behind the `role_usage` command): the requests of every name the port
    routed and its routed switches, the keys of the daemon's document and of the window's schema at
    once.
  - `energy` is the daemon's energy ledger as the window reads it
    (`GET /energy/history?from_ms&to_ms&step`, behind the `energy_history` command: the CPU package
    and the GPU board per bucket and in total, priced by the daemon's tariff, serde twins of
    `protocol::energy` with every key optional, so a figure nobody measured stays `None`).
  - `energy_handover` is its other half, the one-time hand-over of an older `ui.toml` price. The
    poller offers it every dashboard, and the first one with an `energy` component decides. No old
    price, nothing. A daemon that already has a price: the old one is dropped unsent. A ledger that
    cannot keep a price now (`persistence.status` not `writable`): wait. Otherwise
    `{"applies":"whole_history","if_absent":true}` is posted straight to the socket and, on a 200
    only, both keys leave `ui.toml` (every other key stays).
  - Every change of `ui.toml` takes its turn through `PrefsCell::change` (read the values, write
    the file, store them, one change at a time), so the window's own write and the removal of the
    old price never undo each other.
  - `DesktopCore::set_prefs` keeps the core's own copy of the two keys, so a window that sends its
    stale preferences back cannot bring an old price into the file. The first client that hands an
    old price over wins; a later one (the terminal dashboard) finds the daemon's price, drops its
    own key and sends nothing, and the window says which price it dropped in `desktop.log`.
  - `poller` is the one thread that reads `GET /dashboard?models_rev=N` tagged `gui-poll`, merges
    the daemon's `{"unchanged": true}` marker on the Rust side, keeps one slot for the newest
    snapshot (one `Arc<DashboardView>` that the mailbox, the event and the tray read, made once per
    poll, its `status` decoded once and its `digest` the hash of the daemon's answer). It picks the
    pace of the window (one second, a quarter second while a request is in flight, two seconds
    once the window has been unfocused for a minute, or one while a request runs, and five seconds
    while it is hidden).
  - `product_link` attaches the service to the daemon and watches the service's state, so a job's
    progress is an event even while the daemon is down.
  - `unadded` turns a download that ended with its file and no catalog row into one
    `download_not_added` notice per job, which the watch sends after the product event and remembers
    for the life of the core, so a reloaded window does not tell it again.
  - `events` is what it publishes, on the channels and with the bare payloads the webview's schemas
    read. The dashboard's payload is lent from the shared view, never copied, and the shell sends a
    dashboard only when its digest is not the one it sent last (`desktop/src-tauri/src/sent.rs`).
  - A daemon's answer carries its own clock and counters, so on a live daemon it differs every
    poll, and the rule holds back only a poll that read one publish twice, while a page that has
    painted is sent the next one whatever it is.
  - The model list, 98 % of the document, goes only with a dashboard whose `models_revision` is
    not the one whose list was sent last, and every other dashboard goes without the `models`
    member (`Listing::Held`: 3.6 KB instead of 178 KB at 70 models). Because the daemon's revision
    moves exactly when a field of a row does (`supervisor::tests::models_revision_walk` walks every
    field of a row), the page keeps the list it holds.
  - A page that holds none for the revision an event names applies nothing of it and reads
    the whole document by command (`desktop/ui/src/api/dashboardList.ts`), and a page that reports
    it painted is sent the list again, so a window opened late, a reload and a second window each
    get theirs. The product event is sent on a change of the service's fingerprint only.
  - `token` is the gateway token's door (the clipboard, a reveal that is redacted in every form
    and zeroed on drop, and a regeneration that stores and never returns).
  - `prefs` reads and writes `ui.toml` key by key, and its `SessionLanguage` is the language
    `auto` follows, read from the session's locale as the tray reads it (on Windows the display
    language), which the window's `session_language` command hands to the webview beside the
    preferences so the window, the tray and the shell resolve `auto` alike.
  - `preview` answers what a model-detail screen shows before an edit is saved
    (`DesktopCore::profile_preview`, behind the `profile_preview` command). It takes the knob edits
    and, optionally, the raw arguments the person is still typing as tokens and `reader`, the
    picture reader the page has staged and not applied (`{"on": <bool>, "bytes": <number>}`, which
    the estimate and the fit then count: `DesktopCore::profile_preview_staged`).
  - The same document is then answered over the row with those `args` in place of the saved ones —
    `profile_edit::with_args` puts them into the catalog text first, since a lift only takes tokens
    out — and the typed edits lift out of the arguments that were typed. The answer's
    `catalog_revision` is still the file's and nothing is saved.
  - Typed arguments are capped at the edge (`MAX_ARGS` = 1024 tokens and `MAX_ARGS_BYTES` = 64 KiB
    in all, refused with `PreviewError::TooManyArguments` / `ArgumentsTooLong` before the catalog is
    read). So a pasted file or log costs no read, parse or scan, and `preview_args_tests` holds the
    preview over typed arguments to the preview of the catalog once those arguments are saved
    (command, conflicts, locks, warnings).
  - `untyped_args` lists the raw options the engine's knob table has no row for, with their values
    as written, from `desktop::untyped`.
  - The answer carries the VRAM estimate in its parts: the weights, the engine's allowance, the
    cache **at the precision the edited launch caches at**, and `projector_mib`, the projector its
    card holds. It carries the row's `max_context` — the ceiling of the model as its own file
    states it, widened by the rope scaling the launch applies, from
    `launcher::plan::file_facts::read_metadata` and `launch::max_context`, `null` when the file
    states no length —.
  - It carries every knob as editable, locked with the lift's refusal (`KnobGate::Locked`: the
    library's own sentence **and** beside it the refusal's stable `code`, with the `field` and
    `option` names its words fill — `launch::lift::LiftError::refusal`, PL1, so a German page words
    the kind in German and never repeats the English sentence), or held by a raw argument. It
    carries the effective command with the overridden flags struck — the line a start runs,
    decorated and on the gateway's private port (`LaunchPlan::started`, which `ib dry-run
    --effective` prints too) —, the precedence ladder, the warnings of the rules that read the
    model file, the one-time argv diff of a first lift and the identity change.
  - It lifts the edits and rewrites the catalog text through the shared path
    (`profile_edit::lift_all`, `profile_edit::candidate_text`), loads that text the way the daemon
    loads it (`config_edit`) and resolves the row's plan at `LaunchRole::Preview` (`launcher::plan`),
    against the catalog this core edits — the file the daemon names, held by
    `ProductService::catalog_path`.
  - It reads that catalog, the metadata of the weights file, the size of the projector the launch
    loads, and **writes nothing** and makes no catalog that is missing.
  - `profile_preview` itself asks the daemon for nothing but that one `GET /status` read, and the
    machine it judges against is a fact its caller samples with `launcher::preflight::read_memory` —
    the one measuring the OOM preflight does. It is the card, the host, and the device memory of
    the process group named by one `GET /status` read the core makes, which is the model a switch
    stops, so a preview taken while a model runs counts what it holds as coming free (the row that
    runs and every other row alike). A card the host cannot read answers `unknown`, never `nofit`.
  - The update of the app itself (`product::app_update`, doors in `service::app_update`):
    - **The look.** One GET of `https://github.com/mgeldi/inference-brain/releases/latest` through the
      feeds' client, whose redirect names the version. No API is asked. A ticker of the shell
      asks the core once a minute whether a look is due: a day after the last answer, an hour after a try
      without one, never while the switch is off or with `--attach-only`. A newer version is told once, as
      `Notice::AppUpdateAvailable`.
    - **The download** is the product action `download_app_update`, a job. It reads the release's
      `SHA256SUMS.txt`, loads the file through the download cache and keeps it below `app-update/` only
      when its digest is the listed one. The Linux package is also unpacked and its `ib` run once
      (`--version`).
    - **The way** is read from the install: `uninstall.exe` beside the programs is the setup's copy,
      a line for `ib` in the manifest of `install.sh --user` is the package's, and any other copy
      is not replaced.
    - **The install** (`app_update_install`) is refused while a job runs. The setup is hashed again; the
      package's `install.sh` runs first, over the programs of the running app. Then the
      shell stops as for a Quit, and only after the daemon has ended it starts the successor: the
      setup with `/P /R /UPDATE`, which starts the app again, or a shell that waits for this process
      to leave and starts the new window.
    - The commands are `app_update`, `app_update_check`, `app_update_set` and `app_update_install`; the
      window names no file and no address in any of them.
  - The `engine_facts`, `engine_offers_set` and `engine_release_check` commands are
    `DesktopCore::engine_facts`, `set_engine_offers` and `check_engine_releases`: three doors
    over the product service's Engines facts, the opt-in flag it keeps (`product::engine_facts`) and
    the check of the release feeds that is asked for now.
  - `costs` answers the price of every option of the model page at once (`DesktopCore::profile_costs`,
    behind the `profile_costs` command, `desktop::preview_costs`): a bounded list (24 candidates,
    longer refused with `TooManyCandidates` before anything is read) of candidate launches, each the
    row's knob edits with one option chosen.
  - Each is answered in the order it was asked with the preview's estimate and verdict for that
    launch, the split of its weights between the card and system memory (`gpu_mib`,
    `weights_gpu_mib`, `weights_ram_mib`), and the bytes of the look-ahead head's blocks it loads
    (`draft_mib`: `min(depth, block_count)` of the file's `blk.<n>.nextn.*` tensors, from the same
    GGUF scan). It also answers `spills` for a launch that leaves weights in system memory, and a
    typed `gap` for every option the arithmetic cannot price (`refused` with the words of the engine
    rule that refuses it, `cache_unpriced`, `weights_unpriced`, `offload_rules`, `unweighed`).
  - It makes one read of the catalog (its text parsed once for the whole list,
    `profile_edit::PreparedText`, each candidate derived from that document, and the parse that reads
    a candidate back is the one `Config::load_parsed` lays the machine's layers over, so a candidate
    costs one parse of the catalog text and not three). It also makes one read of the model file for
    the whole list (the tensor table with `Want::TensorWeights`, kept per version of the file by
    `model_header`: path, length and modification time). The candidates are priced side by side on
    up to four scoped threads (`side_by_side`: one counter, the caller's thread among them, answers
    in the order asked), on the same functions the preview and the model rows use, nothing started,
    nothing saved, and nothing guessed where a figure is not derivable.
  - `preview_costs_tests` holds the cost of one option to the preview of the same launch and the
    whole list to one file read. The window's card, chips and preset cards read it, and a shell
    that has no such command leaves the page without figures and says so
    ([control-api.md](control-api.md#the-price-of-every-option-in-the-model-page)).
  - `facts` answers what stands behind the options of the Expert view of a row
    (`DesktopCore::profile_facts`, behind the `profile_facts` command). Every choice of each setting
    with a closed set of words — the cache types from the engine's own table (`EngineSpec::kv_types`),
    the speculative methods from the words a knob spells differently — as available or locked with a
    stable word.
  - The stable words are `needs_build`, naming another runtime of the catalog whose files say it has
    the feature, or none; `unsupported`; `unknown`, for a build whose files cannot say whether it has
    the feature — the program moved, a layout the rule does not know — which is "cannot tell" and
    never "available". The window keeps such a choice selectable and says only that the library
    cannot tell.
  - The locks come from the engine's declaration (`KnobDecl::value_needs`, `unspellable`, the value
    rule) and the features of the build the row runs on, read from its files now
    (`backends::builds::read_files`: the rules that scan the program and the libraries beside it, no
    process is started).
  - Plus the layers, the MTP head and the thinking of the chat template of the model file (the
    bounded GGUF reader, tensor names included; the template is kept only within its bound, and one
    it will not keep is **unknown** and never "does not think"). It also names the projector the
    launch names with its size, the sampling sets of the row's runtime-mode profile, and whether a
    draft model is there. Whether a draft model is there is **unknown** whenever a smaller model of
    the catalog exists, because the reader keeps no vocabulary to compare tokenizers with, and none
    only when no model is smaller (a launch that names its own draft model has one).
  - A file or a build it cannot read is `None` or unknown, never "missing", and nothing is written.
  - `suggestions` answers the two reads of the tuning recipes of this machine
    (`DesktopCore::recipes_list` and `recipes_fit`, behind the window's `recipes_list` and
    `recipes_fit` commands). It answers the validated files of the `recipes` directory below the
    product data root as `RecipeView`, in file-name order — each with the size of its file and its
    summary in German where the recipe states them, and the measured machine as numbers (cards,
    their memory, system memory) so the window words it per language. It also answers
    `Recipe::auto_fit` of one of them against the hardware inventory of the product service. It
    writes nothing, never asks the hub (a size the recipe does not state is unknown) and reads no
    daemon.
  - `crash` answers the window's `crash_summary` and `open_crash_folder` commands
    (`DesktopCore::crash_summary` and `DesktopCore::open_crash_folder`). It reads the last lines of
    one crash bundle the Supervisor wrote when a model stopped by itself —
    `<log_dir>/crashes/<unix_ms>-<model>-pid<N>/`, named by `last_crash_log_dir` of the status — out
    of that folder's `raw-logs.json` through `platform::fs::open_regular_within` (a regular file of
    at most 2 MiB; a bigger one is refused and never read in part).
  - It keeps the lines of the process the folder names (`pid<N>`; a line that names none stays)
    that carry a word of trouble (` E `, ` W `, `error`, `Error`, `failed`, `exiting`, `Traceback`,
    `panicked`) of the **backend's standard error**. The answer is `{ "path", "lines" }`, the folder
    as the window gave it and the last twenty of those lines in the file's order, oldest first, each
    forwarded with its control characters read as spaces so one line of the file stays one line of
    the reply.
  - **Only a folder directly below `<log_dir>/crashes` of this install's own log directory is a
    crash folder**, the log directory and the target being canonicalised. So a symbolic link planted
    in `crashes`, the log directory itself, the `crashes` folder, a sibling and any path with a `.`
    or `..` part are refused with a `DesktopError::Refused`, which the shell sends as the
    `crash_path` kind the page branches on. The open of a folder goes through the same door, so the
    file manager is never handed a path the read would not read, and neither command writes anything
    or starts a daemon.
  - `error` is one typed enum whose `Display` is the words a window shows.
  - `raw_refusal` names a raw argument the product refuses itself — an option it sets itself, one
    the installed engine's files do not name, one the supervised adapter does not pass to its
    engine, a value the launch builder refuses — as a `raw_*` word with the option and the value.
    The shell sends it beside its `kind` so a window words it in its own language. An engine's own
    words never take that way and reach the window raw.
  - `route` keeps the page the window closed on, because the shell destroys the webview on a close
    and builds a new one on that page.
  - `stop_saves` says from the newest dashboard and `BackendKind::capabilities()` whether a Quit
    has a model's memory to save, which the window's "Stopping" state tells a person. A core that
    only attaches, `--attach-only`, asks the daemon for nothing on Quit and Force stop, and saves
    nothing.
  - `scan` is the wizard's **read-only** look at what the machine already holds — LM Studio's models
    folder and its runtime builds, a Hugging Face hub cache of GGUF files, and a `llama-server` on
    `PATH` — answered as one `FoundInstall` per finding. The places it may look are named only by
    `platform::paths::installs`, it reads nothing outside a root (a link whose target leaves the
    root is ignored; a hub snapshot's link into `blobs` is followed once, and a directory is
    entered once). It opens no model file (a model is a `.gguf` name and the `stat` of that name),
    it writes nothing, and it stops at a depth and a listing bound, so one scan of a full home
    cannot hang.
  - A finding is the input of `AdoptRuntime` / `RegisterModel`, which reference the files **in
    place**, and adoption is not this module's business. It is the one part of `desktop` that never
    talks to the daemon (the window's `scan_installs` command is `scan::existing_installs` itself,
    and needs no core).
  - The window's `locate_runtime` command is the same kind of door over `product::locate_runtime`
    (a failure is `DesktopError::Locate`, whose words are the lookup's own and go to the shell's
    log; the window says a sentence of its own). And `DesktopCore::model_serving` is the one fact it
    asks of the core: whether the newest dashboard shows a process or a start, switch or stop in
    flight, which holds the version probe back.
  - The Tauri crate `desktop/src-tauri` is a thin shell over this module; the webview never reaches
    the daemon.
  - `webkit_dmabuf_workaround_needed`, `webkit_dmabuf_workaround_needed_in` and
    `apply_webkit_render_environment` are the public doors over the probe and the environment write
    in `platform::render`; `install_shutdown_handlers` is the door over `platform::signals`.
  - `shell_log` is the shell's own log, `desktop.log` in `app.log_dir` (the folder the window's
    "Logs" entry opens). `note` says a line on standard error and appends it, and `start` (called by
    the shell once the core is up, with `DesktopCore::log_dir`) says where the folder is and writes
    the lines that were said before. The file is created 0600 through `platform::fs::private_file`
    (no link followed), moved to `desktop.log.1` at 1 MiB with one rotation at a time (an atomic
    flag, no lock across a write), a line is cut at 4 KiB and a failed write is said once and never
    fails the caller.
  - `timing` is the shell's stopwatch, off unless `INFERENCE_BRAIN_TIMING=1` (read once, in the
    shell's `run`; off, one atomic load). It keeps the wall time of each command
    (`commands::core::blocking`, named by the `async fn` of its wrapper), of each event with its
    payload's size, of the parts of a poller turn and of a page's paint. They are kept as the last
    1,024 samples per name behind one mutex, plus the steps of the core's own start and the marks of
    the shell's, and said by the shell to `desktop.log` as `timing ...` lines when the window is
    destroyed and when it leaves (`desktop/src-tauri/src/timing_log.rs`). The daemon has no probe.
  - `tray` is the tray as data: the `TrayModel` the tray app builds, read from the poll's document,
    rendered into entries whose labels are keys (`TrayLabel`), each with the action a click asks for
    (`TrayAction`). The status and lease lines are data too (`StatusLine`, `LeaseLine`), so the
    words are the shell's table, in English and German.
  - `open` is the owner's own windows the shell may open — a terminal with `ib tui` or
    `ib hibernation settings`, the file manager on the log folder, on one crash folder of the
    product's own log directory (a path `crash::crash_folder` accepted first), and on the models
    folder of this PC. It is the folder `product::models_dir_of` resolves from the catalog the core
    edits: its data root's `models`, or the absolute `model_dir` the catalog names — the window
    sends no path.
  - It may open a web address in the system browser (`platform::process::spawn_detached`, the one
    unowned spawn rule 6 allows) — and the "Start at login" entry, written by `app::autostart` with
    this executable and `--autostart` as its line (quoted when the path needs it).
  - A core that owns its daemon makes the entry at its start when the setting is on and the entry is
    missing or stale (`open::make_entry_at_start`). What the window and the tray show of "Start at
    login" is `login_watch`, which reads `app.toml` and looks at the entry at every poll, so it is
    on only while the entry is in place. It also tells a session that runs no XDG autostart entries
    (`platform::session`) with the line to add to the compositor's own startup list (`manual_start`,
    the snapshot's `autostart_manual`). A core that only attaches writes nothing.
  - "Start at login" is one setting, `app.toml`'s: `DesktopCore::dispatch` carries the window's
    `SetAutostart` out through `set_autostart`, the call the tray makes, as a job that is done when
    it is made, and every product snapshot the core hands out or publishes shows that value. The
    product service's own writer is not used by the shell, and one `autostart_gate` carries the
    whole of a toggle — the copy of `app.toml`, the write of the entry, the write of the file and
    the recorded value — so the tray's toggle and the window's cannot interleave and leave the
    three telling different things.
  - `revive` starts a daemon this core started again when it exits with a failure: at once, then no
    sooner than 5 s after the last try, at most 3 starts in 5 minutes, never for a clean exit or an
    attached daemon.
  - The Tauri crate `desktop/src-tauri` is a thin shell over this module; the webview never reaches
    the daemon, calls only the commands of `commands/core.rs`, and is granted each of them one by
    one in `capabilities/main.json` and `permissions/app-commands.toml`.
  - `desktop::preview_reach` is the `context_reach` member of the preview, built over the row, its
    plan, the file's facts and the states of the three rope knobs
    (`launch::context_reach::offer`; the shipped table decides). It carries the length the file
    states, how the launch's own rope words stand to the product, the family of `pairs/context.toml`
    the row matched and the stops the Memory slider may offer past that length, with their source.
  - `desktop::preview_edits` is the `edits` of the preview command, the fields to set and the fields
    that leave the row (`unset`, applied first).
  - `desktop::preview_reader` is the picture reader the model page has staged and not applied: the
    preview counts its bytes (on) or none (off) for the projector, in the estimate and in the fit
    (`DesktopCore::profile_preview_staged`).

`testkit` and `test_ports` are declared in `src/lib.rs` for test builds only. The
binary files and `src/main.rs` are not modules of the graph. `test_ports` keeps empty lock
files in a directory named `inference-brain-test-ports` under **each** base it can use: the
host-wide `/tmp/inference-brain-test-ports/` (`-<uid>` is added to the name when another user
owns that directory) and the same name beside the build directory of the running test binary. A
slice counts as taken only when the lock succeeds in every usable base, so concurrent test
binaries never draw the same loopback port — including a run whose `/tmp` is a private namespace,
which shares only the build directory with the host runs of the same worktree. The files stay
between runs and nothing else is written there.

Where a test can bind the port itself, `testkit::Bound` takes it from the kernel at the ask and
keeps the listener, and `GatewayPorts::serve_on` hands that listener to the accept loop. So no
number is named before it is bound. `serve_on` exists in test builds only: the daemon has no
listener of its own to hand over and goes through `ensure_host`, which binds. The two share
production code — `replace_listener` (retire the previous listener, put it back if the new one
does not stand, track the new one), `take_over` and `attach` — and `serve_on` refuses a listener
that does not stand on the port and an address the host resolves to. The pool stays for the
ports that must be known before anything binds them — a child's command line, the backend port a
gateway derives from a public one, a port nothing may listen on.

Tests that live beside the module they test, in a file of their own, are declared in the parent
and built for test targets only — `supervisor::gateway_host_tests` is the tests of
`supervisor::gateway_host`, moved out so that a change to those tests never moves the size of the
module under test. Such a file is a test module: it holds no production logic.

## Process ownership

```mermaid
flowchart LR
    shell["Desktop shell<br/>inference-brain"]
    tray["Tray app<br/>ib app"]
    tui["Terminal UI and CLI<br/>ib"]
    other["Local clients<br/>lease holders, agents"]
    infer["Inference clients"]
    daemon["Daemon<br/>ib daemon"]
    backend["Backend<br/>own process group"]
    sidecar["Approval sidecar<br/>optional"]

    shell ==>|owns or attaches| daemon
    tray ==>|owns or attaches| daemon
    daemon ==>|owns| backend
    daemon ==>|owns| sidecar
    tui -.->|control socket| daemon
    other -.->|control socket| daemon
    shell -.->|control socket, one poller| daemon
    tray -.->|control socket| daemon
    infer -.->|gateway port| daemon
    daemon -.->|backend port| backend
```

Thick arrows are ownership, dotted arrows are requests.

- **The desktop shell owns the daemon the tray app's way, or is the tray app's
  window.** `desktop::DesktopCore` takes the same per-user `app.lock` `ib app`
  takes, so a window and the tray cannot own one daemon at once. It attaches to
  a daemon that answers, starts `ib daemon --idle` as an owned child when none
  does, and opens the product service **attached**
  (`ControlAction::AttachSupervisor { allow_lifecycle: true }`) rather than
  through the service's own supervisor-start path. The shell is the one owner,
  and the webview talks to no socket at all — one poller thread in the shell
  reads `GET /dashboard` and pushes events.

  - The service is opened on the catalog the daemon is started with
    (`app.toml`'s `config`), and `catalog_link` binds it to the catalog a daemon
    that answers **names** (`configuration.catalog_path` of `GET /status`) from
    every status the poller reads and again at the door of every catalog write.
    So an edit from the window lands in the file the daemon loads, and never in
    a file the window was not showing.
  - A window may not send `StartSupervisor`, `AttachSupervisor` or the raw
    `Request` proxy, **with no exception**, nor store or remove the gateway
    token as a credential.
  - The context probe of the Expert view has typed actions of its own,
    `ControlAction::ContextProbe` with a `ProbeCommand` (`Estimate`, `Start`
    and `Cancel`). It carries a model, the preset it is loaded with (named by
    the window, never defaulted by the service) and a depth, from which the
    product service writes the daemon's `ProbeRequest` body, under the
    operations lock and the lifecycle permission like `StartModel`. So a field
    the daemon's request gains later reaches the window only when someone adds
    it to the action. A daemon that has gone is started again through
    `DesktopCore::start_daemon`.
  - A Quit waits for the daemon on a thread of its own, and a Force stop from
    the window brings that wait to its deadline, so leaving never orphans the
    daemon.
  - In the shell, closing the window is a `prevent_close` and a hide to the
    tray (also while a stop runs) that destroys the webview and ends its web
    process, so the hidden state holds no page and no web process. The shell's
    own process keeps the libraries the first window loaded and WebKit's
    network process stays: about 165 MB hidden against about 310 MB shown,
    `docs/development.md`.
  - `webview::Frame` builds the window again from the entry of
    `tauri.conf.json` (`create: false`) on the page and at the size the last
    one closed on. `webview::Gate` holds a show that comes while the toolkit is
    still closing the old window (a close that follows takes the show back).
    The toolkit's own exit request after its last window is held
    (`window::exit_requested`), because the tray is the app; an exit request
    that is not the stop's own end is held until the stop reports
    (`window::exit_requested`).
  - The tray's menu is `desktop::tray` rendered with the shell's
    English/German table of words. The seconds of a stop go out on
    `ib://quit-progress` (none for a Quit that leaves the daemon alone), and
    the question of a tray Quit while a setup is under way goes out on
    `ib://quit-ask` (`DesktopCore::setup_underway`; a window the tray's show
    builds hears it again once it has painted), the two event channels the
    shell owns.
  - The shell crate is written against its own small traits
    (`window::Door`, `clipboard::TokenClipboard`, `tray::TrayView`), with the
    toolkit behind `doors` and `tray`.
  - On Linux the notification is the one thing the shell sends to another
    process itself: `notify` makes the
    `org.freedesktop.Notifications.Notify` call over a session-bus connection
    it keeps for the life of the process (25 s method timeout). It runs on a
    short thread per call that ends when the call returns or times out, because
    the notification plugin would name the sender after the executable.
  - Every command the webview calls goes through one wrapper
    (`commands::core::blocking`) that writes the sentence of a rejected command
    once through `desktop::shell_log`, to standard error and to `desktop.log`
    in the log folder (0600, moved to `desktop.log.1` at 1 MiB, a failed write
    never fails the command). So the log the "Logs" entry opens holds the
    sockets and paths that the window's own words leave out, and so does every
    other line the shell says (`say!`).
  - `shell::Shell` is the one object that holds the core, and its threads are
    owned: the stop's runner, the worker that carries out the tray's clicks
    that can wait (`worker::Worker`: a lease taken back, a model started, a
    file written, a keyring answered) and the watch (`worker::Ticker`). So the
    toolkit's main thread never waits for one and a slow click never stands
    between a person and their window.
  - The icon, "Open window" and "Quit" are carried out on the thread that heard
    the click, because none of them can wait, and the tray is drawn again only
    after a click the worker carried out.
  - Every command is `async` and runs its call on the pool for blocking work,
    for the same reason. A start that cannot go on is turned into a message and
    a status (`startup`), never into the toolkit's panic.
- **The window beside the tray app takes no seat of its own.** Whoever holds
  `app.lock` owns the daemon, and the tray app (`ib app`, light: no webview in
  its process) holds it for as long as it runs. Its menu opens the window with
  `inference-brain --attach-only --app-config <its app.toml>`, a detached spawn
  that may outlive the tray.

  - A start of the shell that finds the lock held **and a daemon that answers**
    (`desktop::start::Seat::WindowOnly`; `DesktopCore::window_only`) is that
    owner's window, whoever started it, the tray or a launcher entry.
  - It takes no lock; it attaches only (it starts, stops and touches no daemon:
    the `attach_only` rules apply, Quit and Force stop end the window and ask
    the daemon for nothing).
  - The shell builds **no tray icon** (the tray app is the icon, so there is
    never a second one).
  - The **last window going ends the process** (`Shell::exit_requested`: there
    is no tray to keep it, and a hidden shell would hold its WebKit libraries
    for nothing), leaving the tray app and its daemon running.
  - A second launch is turned to the open window by the single-instance plugin.
  - The notices that are the daemon's story (`Notice::is_told_by_the_tray_app`)
    are the tray app's to tell once.
  - "Start at login" writes the tray app's entry (`ib app --autostart`,
    `open::LoginTarget::tray_app`), not the window's.
  - A held lock with no daemon behind it stays `AlreadyRunning`.
  - The lock is never taken twice, so the guarantee "one owner" holds; the
    window owns nothing, so there is nothing a second owner could contend for.
- **The tray app or the GUI owns the daemon.** Each starts `ib daemon --idle`
  as a child through `platform::process::spawn_owned` (`app::daemon_child`,
  `product::service`).

  - The command line comes from `daemon_launch`, which also pipes the child's
    standard error into `daemon-start.log` until the daemon serves, so that a
    daemon that dies in its first moments says why. The daemon then drops the
    pipe, so an owner that dies cannot break the stop its death asks for, and a
    daemon that ends on an error after it served leaves `daemon-last-words.txt`
    in the log folder instead.
  - The child leads its own process group (Unix) or runs in a private job
    object (Windows) and dies with its owner: `PR_SET_PDEATHSIG(SIGTERM)` on
    Linux, `KILL_ON_JOB_CLOSE` on Windows.
  - If a daemon already answers on the socket, the tray app attaches to it and
    the GUI attaches read-only (a GUI that finds the tray app's lock held and
    its daemon answering is the tray's window and attaches read-only too).
  - Quit in the tray app asks the daemon to shut down and waits up to 150 s for
    it. An owned daemon that does not go in time is killed, after its model
    server's group; for an attached daemon the tray app only waits for the
    socket to disappear and reports a timeout.
- **The terminal UI** (`ib` with no arguments) attaches to a running daemon. If
  none runs, it hosts one on a thread of its own process for the length of the
  session (`cli::session`, `daemon::run_daemon`).
- **The daemon owns the model server.** The supervisor spawns the backend through
  `process_lifecycle`, which forks with `spawn_child` on a thread that lives as
  long as the daemon, into its own process group when the backend's
  `process_group` capability says so, with `die_with_owner(Kill)` armed. The
  approval sidecar is a second backend owned the same way, and so is the backend
  of every case of a measured context probe (`context_probe::child`): it gets its
  own group and its own systemd scope (the case log says how that went), dies with the daemon and is torn down as a group. A backend's group is
  not the daemon's, so signalling the daemon's group alone would leave the model
  server behind. When the tray app has to take the model groups down itself, it
  uses the PID and birth time from the daemon's last status and signals through
  `signal_group_if_same`, which refuses a recycled PID.
- **Backends, and the daemon an app starts, run in cgroups of their own.**
  Ownership and cgroups are different axes: the daemon owns its backend as a
  child (process group, `die_with_owner`), and a userspace killer chooses by
  cgroup.

  - `systemd-oomd` kills a whole cgroup, only a leaf, by its swap use or
    reclaim under pressure, so a backend that shared a cgroup with the daemon,
    the gateway and the desktop session made the session the victim
    ([decision 0006](adr/0006-backend-scopes.md)).
  - After the spawn the supervisor asks its host (`ProcessHost::place_in_scope`)
    to move the child into `inference-brain-backend-<model>-<pid>.scope`;
    `spawn_idle` does the same for the daemon an app or the desktop window
    starts (`inference-brain-daemon-<pid>.scope`).
  - The child is moved, not spawned there, so it stays the owned child it was.
    The user manager moves it from wherever it is, a login session's scope
    included. [Operation](operation.md#backends-in-their-own-systemd-scope) has
    what a person sees.
- **Nothing restarts a model on its own.** `recovery_on_unexpected_exit`
  defaults to `stay_stopped`; a client that needs the GPU takes a lease instead
  of stopping the daemon.
- **Two ports serve a model.** Clients talk to the public port, which the
  gateway (`inference_gateway`) binds in the daemon.

  - The backend listens on a private port: the one derived from the public port
    (public + 10000, wrapping above 65535) when it binds, else the next free
    one after it, settled at every launch (`supervisor/backend_port.rs`)
    because the connections of an engine that stopped keep its port unbindable
    for about a minute.
  - The gateway is why a switch does not change a client's address. One model
    answers a public port, and a request that names another is the switch that
    moves the endpoint: fenced while it runs, so no stream is cut, owning no
    permit so nothing it queued is cancelled, and admitted only after it lands.
  - The gateway reads a request whole before it admits it, so a slow client
    holds a connection and never a place in the admission queue; the deadlines,
    the size limit, the budget for all bodies and the caps on connections are
    in [the inference endpoint](control-api.md#the-inference-endpoint).
- **Signals go only to what the product spawned** (style rule 5), and the only
  unowned spawn is `spawn_detached`, for the terminal and file-manager windows
  the tray opens for the user.

## The switch sequence

`POST /switch` starts a replacement model. The reply comes back once the
replacement is spawned, not once it serves; a client that needs a serving model
polls `GET /status` until `startup.state` is `ready`.

Saving an edited model uses `control_protocol::conditional_restart`. It checks the live catalog
key and captures the launch identity under the supervisor lock. Credentials and memory
preflight are read outside that lock. Immediately before relaunch, the handler takes the lock
again and checks the key, process and generation. An external switch during those reads
therefore leaves the new launch serving.

```mermaid
sequenceDiagram
    participant C as Client
    participant R as Route and worker
    participant S as Supervisor
    participant O as Old backend
    participant N as New backend
    participant W as Watchers

    C->>R: POST /switch
    R->>R: resolve the launch, read its credentials (no lock held)
    R->>S: switch_selected_model_outcome_with (lifecycle lock held)
    S->>S: validate the launch, use or repeat the credential reads
    S->>S: pre-start hooks, hibernation loading
    S->>O: save the prompt cache (saving_cache)
    S->>O: shut down, terminate the group, reap (stopping)
    S->>S: wait for GPU memory to return (releasing_gpu)
    S->>N: spawn (spawning, then loading)
    S-->>R: outcome
    R-->>C: 200, replacement spawned
    N-->>W: ready marker or health check
    W->>N: restore the prompt cache (restoring_cache)
    W-->>S: startup state ready (transition ready)
```

1. **Route.** `control_protocol::dispatch` hands each mutation, except
   `/shutdown` and `/context-probe/cancel`, to `ControlPlane::submit`, which
   queues it for the single lifecycle worker. The job reloads the catalog if its
   files changed, runs `mutation`, and publishes a fresh snapshot so that the
   next read sees the result.

   - The routes that replace the running model (`/switch`, `/mode`, `/restart`,
     `/fallback`) first read the credentials of the replacement, with no lock
     held (`control_protocol::credentials_before_lock`).
   - A short Supervisor lock takes a snapshot of the catalog and names the
     launch, the plan is resolved and checked from the snapshot, and
     `LaunchPlan::materialize` reads the `@credential:` values it names into a
     `SecretEnv` (10 s in all).
   - A credential that cannot be read answers the request there, with the old
     model still serving.
   - A launch that would not start, and a lifecycle that is reserved (a context
     probe, a GPU lease, a daemon that is shutting down), are left to the locked
     section, which reports them in its usual order and reads nothing.
   - A reservation that begins while the keyring is read still wins over the
     credential error.
   - The route reads before the lock, so a credential error is reported before a
     busy port or an unconfirmed staged release, which need the lock and the
     state it guards.
2. **Validate.** `switch_outcome_unleased` builds the plan through
   `launcher::build_command` and checks it (`LaunchPlan::check`). A request that
   fails here never touches the running model, and never selects a fallback.

   - The route has asked `ask_for_switch` before the lock, which measures the
     card (with the device memory of the outgoing primary counted as free) only
     for a launch that can be judged and a lifecycle that is not refused.
   - `switch_prepared` judges the plan against it: a launch whose weights cannot
     fit is refused (`409`) before anything stops unless the request overrode it,
     and a warning rides the reply and the event log.
   - It then uses the secrets the route read if they are for this request against
     this catalog and are those of exactly the credentials the command names
     (`SecretEnv::covers`); otherwise it reads them again, still under the lock
     and still before anything stops.
   - A credential that cannot be read refuses the switch like any other invalid
     request.
   - `/stop` is the exception: it stops on purpose, so the fallback it brings up
     reads its credentials when it spawns.
3. **Prepare.** `start_plan` (`supervisor/start.rs`) checks that
   the daemon is active, reconfirms any staged release, checks that nothing
   answers on a new backend port (a port that is only held by the remains of an
   engine's connections is not refused), reads the credentials if the route did not (or read
   them for another launch). It binds the gateway's public port (the first step
   that changes what the daemon listens on, so a refused launch has not
   touched it), acquires the host performance hold, advances `transition.generation` and runs the pre-start
   hooks (best effort). It then marks the hibernation state `Loading`, which
   advances the admission epoch and so cancels permits of the old generation.

   - Every start enters with the command as it was built (a lease that ends, a
     probe that restores the model and a wake from hibernation hand over the
     command the model was started from, which the supervisor keeps beside the
     decorated one), so a restart decorates exactly like the first start.
4. **Save the cache, stop.** `stop_child` (`supervisor/stop.rs`) publishes
   `saving_cache` and saves the prompt cache. It waits for a restore still in
   flight, and fails the switch with the old model still serving if that wait
   overruns. Then it publishes `stopping`, cancels the readiness watcher, asks
   the backend to shut down over HTTP if its capabilities declare it, terminates
   the process group and reaps it.

   - A worker the backend started in a process group of its own (Strata's) is
     reached too, in two steps. Before the backend is asked to shut down (a
     native shutdown ends the leader first, and the workers are nobody's from
     then on) the stop remembers every descendant outside the group with its
     birth time (`Workers::note`, `platform::process::Escaped`, in
     `process_lifecycle::family`). While the leader is still there to be
     terminated, the termination sends the same SIGTERM and SIGKILL to those
     identities, and once the leader has exited it gives them the rest of its
     2 s grace and kills what is left.
   - After the terminate, on either path, `Workers::end` sends SIGTERM to any
     that still run, waits `WORKER_GRACE` (2 s, `supervisor/stop.rs`) and sends
     SIGKILL to the rest, then looks up to 1 s (`SWEEP_SETTLE`) for them to be
     gone.
   - On the native path the terminate finds the leader gone and signals nothing,
     so this is the only grace the workers get: a worker that outlives a native
     shutdown costs the stop up to 2 s plus that second, and none that runs costs
     it nothing. No worker outlives the stop of its model (Linux; a Windows job
     holds the whole family already).
5. **Wait for the GPU.** `await_gpu_release` publishes `releasing_gpu` and waits
   until the outgoing model's device memory has come back, up to 60 s. It never
   fails a switch: a timeout or an unreadable GPU is recorded as an event and the
   start goes on.
6. **Spawn.** Behind the gateway the supervisor first settles the port the engine
   listens on (`Supervisor::settle_backend_port`, `supervisor/backend_port.rs`).
   It is the derived port when a bind with no reuse flag passes, else the first
   such port of the 31 after it once the first choice has refused a connection
   for 150 ms (only the remains of the old engine's connections hold it) and that
   is not the engine port of another daemon's public port. A first choice
   something answers on is refused after 1 s, as the admission refused it. The
   gate carries the settled port (`Hibernation::serve_from`) and the status
   reports it as `backend_port`.

   - The supervisor decorates the launch plan (`LaunchPlan::decorate`) with what
     the prompt cache decided, prepares performance telemetry (the NInfer request
     log) and publishes `spawning`. It settles the secrets of the launch
     (`Supervisor::launch_secrets`: the ones read before the stop when they are
     the plan's, else the ones the stop of the model this launch restarts handed
     over, and only with neither of those a read of the keyring under the lock).
     It spawns the child, publishes `loading`, and starts the log watchers and
     the readiness watcher. The install keeps those secrets for the model
     (`ManagedModel::secrets`), which is what the stop of a restart hands over.
     The route replies.
7. **Ready, restore, serve.** The watchers set the `ready` timestamp from a log
   marker or an HTTP health check. If the launch carries a prompt-cache restore,
   exactly one watcher claims it, `restoring_cache` is published, and the restore
   runs on its own thread. When it ends, `startup.state` becomes `ready`
   (`ready` therefore means warm).

If the replacement fails after the old model was stopped, nothing is serving, so
the supervisor starts the fallback model and the outcome carries
`fallback_cause`. If the stop left an unconfirmed staged release, it does not
load another model onto the GPU. A failure before the stop leaves the old model
serving, a credential that cannot be read included.

The fallback is an internal start: it reads its credentials under the lock, when
it spawns, because a model whose spawn failed installed no launch and so kept no
secret. The one fallback that reads nothing is the one whose caller restarts the
model that was serving: `/stop` while the fallback model serves, where the
switch stops that model to restart it and hands its secrets to the launch. The
value names that model, so a fallback to another model drops it and reads its
own credential.

The recovery of an unexpected exit carries nothing, not even when the fallback
is the model that died: the reap of that death drops what its launch kept, and
the fallback reads its credential again, before the stop of the launch it runs.
A process may have died because its credential was rotated or revoked, and every
later attempt of that recovery has to see what the store holds now.

## State machines

Three state machines are visible in the status document. They are different
things: `startup.state` describes one launch, `transition.phase` describes the
daemon's current lifecycle work, and the hibernation `Phase` describes admission
and parking.

### startup.state

The state of the current launch, one of seven words. It is not stored. It is
derived from the facts a launch has recorded, checked in this order, so a
cancelled launch is `cancelled` whatever else is true.

```mermaid
stateDiagram-v2
    [*] --> Launch: child spawned
    state Launch {
        [*] --> starting
        starting --> main_loop: main loop marker
        starting --> ready: ready marker or health check
        main_loop --> ready: ready marker or health check
        starting --> failed: readiness deadline passed
        main_loop --> failed: readiness deadline passed
        failed --> ready: late ready observation
        starting --> restoring_cache: ready observed, restore claimed
        main_loop --> restoring_cache: ready observed, restore claimed
        failed --> restoring_cache: ready observed, restore claimed
        restoring_cache --> ready: restore finished
        ready --> unavailable: serving lost
        restoring_cache --> unavailable: serving lost
        unavailable --> ready: serving again before the watchdog's tick
    }
    Launch --> cancelled: stopped, crashed or lent
```

Source: `StartupProgress::snapshot` in `src/readiness.rs`. The order of the checks
is `cancelled`, `unavailable`, `failed`, `restoring_cache`, `ready`, `main_loop`,
`starting`; the type is `protocol::status::StartupState`.

- A launch that carries a prompt-cache restore claims it under the same lock that
  records the ready observation (`readiness.rs`, `supervisor/process_logs.rs`),
  so `restoring_cache` is entered straight from the state the launch was in, and
  a status read never shows `ready` before the restore has ended.
- `main_loop` comes from a log marker that llama.cpp prints (the markers are its
  spec's `ReadinessSpec::Log`). A backend whose readiness is an HTTP health check
  goes from `starting` straight to `ready`.
- `failed` is recorded when the readiness deadline passes. Nothing kills the
  backend at the deadline, so a later ready observation wins and only
  `deadline_exceeded` keeps the history.
- `unavailable` is a backend that was ready and stopped serving. The exit
  watchdog ends such a process tree at its next tick and reaps it as an
  unexpected exit (`Supervisor::end_primary_without_engine`), so the launch
  becomes `cancelled`.
- `cancelled` is set by `StartupProgress::cancel` when the launch is stopped,
  reaped after a crash or lent to a lease. It is final for that launch.
- Only `starting`, `main_loop` and `restoring_cache` count as loading
  (`StartupState::is_loading`), the only time `startup.progress` exists. The tray
  and the cockpit ask the wider `StatusDto::is_loading_in`: a process that is up
  in any state but `ready`, or a start or stop in flight (`transition.phase`
  moving).

### transition.phase

What the daemon's lifecycle work is doing, one of nine words. `spawning`,
`loading`, `restoring_cache`, `stopping`, `saving_cache` and `releasing_gpu`
count as moving (`TransitionPhase::is_moving`), and `transition.state` is then
`running`.

```mermaid
stateDiagram-v2
    [*] --> idle
    idle --> saving_cache: switch, stop or restart
    saving_cache --> stopping
    stopping --> releasing_gpu: device memory sample pending
    stopping --> spawning: nothing to wait for
    releasing_gpu --> spawning: switch or restart
    releasing_gpu --> idle: unload
    spawning --> loading: child spawned
    spawning --> failed: spawn error
    loading --> restoring_cache: restore claimed
    loading --> ready: serving
    restoring_cache --> ready: restore finished
    loading --> failed: deadline passed
    restoring_cache --> failed: engine not serving after restore, or no answer by the deadline
    ready --> failed: serving lost
    failed --> ready: ready observed again
    failed --> idle: unexpected exit, stays stopped
    saving_cache --> failed: restore overran the stop deadline
    stopping --> failed: staged release unconfirmed
    note right of failed: a reaped child publishes failed from any phase
```

Sources: `publish_phase` in `src/supervisor/start.rs`, `stop.rs` and `recovery.rs`,
and `StartupProgress::publish` in `src/readiness.rs`.

- A switch, stop or restart begins at `saving_cache` from any phase, and always
  passes `saving_cache` and `stopping`, also when no model runs. An unload with
  no device memory pending goes from `stopping` straight to `idle`. An
  unconfirmed staged release can also fail from `releasing_gpu`.
- `failed` is also published when the supervisor reaps a child that exited
  unexpectedly (`reap_exited_model`), whatever phase it was in. The way from
  `failed` back to `ready` is either a late first ready observation or a backend
  that serves again.
- A watcher publishes only while `transition.generation` still equals the
  generation it attached to, so a stale launch cannot overwrite the phase of a
  newer one. Each start advances the generation.
- `phase` and `startup.state` agree only loosely: `failed` here is a transition
  that did not complete, while `startup.state` stays what the launch recorded.

### Hibernation phase

Admission to the inference port and the idle lifecycle, in `src/hibernation.rs`.
The routed switch's fence — its reservation, the owner token it stamps on the
state, the facts a writer records under it and the hand-back that applies them
— is the submodule `src/hibernation/fence.rs`, over the same `State` and the
same one lock. It is independent of telemetry. `/status` shows it as
`hibernation.state`
(`HibernationState`), where `Loading` and `Waking` both read `waking`, and
`Loaded` reads `disabled` when the policy is off.

```mermaid
stateDiagram-v2
    [*] --> Stopped
    Stopped --> Loading: start or switch, also from Loaded, Sleeping and Unavailable
    Loading --> Loaded: ready
    Loaded --> Saving: idle long enough
    Saving --> Sleeping: native state captured
    Saving --> Loaded: capture failed, or a request arrived
    Sleeping --> Waking: request or start
    Waking --> Loaded: ready
    Loading --> Unavailable: start failed
    Waking --> Unavailable: wake failed
    Loaded --> Unavailable: backend exited
    Loaded --> Stopped: manual unload
    Sleeping --> Stopped: manual unload
    Unavailable --> Stopped: manual unload
    Stopped --> Loaded: manual unload rolled back
    Loaded --> Leased: GPU lease
    Sleeping --> Leased: GPU lease
    Leased --> Loading: reload after the last lease
    Leased --> Sleeping: leases ended, was sleeping
    Leased --> Unavailable: reload did not happen
```

Not drawn: `Shutdown` is final, and `request_shutdown` sets it from every phase.
`Hibernation::block` can also set `Stopped`, `Leased` and `Unavailable` from
any phase. A manual unload that fails while the same model still runs is rolled
back (`ManualUnloadReservation::restore`): `Stopped` returns to the phase it
had, which is `Loaded`, `Sleeping` or `Unavailable`; the diagram draws one of
the three. `Hibernation::loading` takes no phase into account; the guards are
in the supervisor (a lease or a shutdown refuses a start first).

| Phase | Meaning | Admission |
| --- | --- | --- |
| `Stopped` | No model; explicitly unloaded or never started. | Refused. |
| `Loading` | A launch is in progress. | Queued until `Loaded`. |
| `Loaded` | Serving. | Admitted; the request runs. |
| `Saving` | Idle sleep is capturing native state. | Queued until `Loaded` or `Sleeping`. |
| `Sleeping` | Parked: the model is stopped and its state is saved, or an idle daemon parked the model it would load (`Hibernation::park`, restore mode `cold_reload`). | Queued; the first request wakes the model. |
| `Waking` | The remembered model is being started again. | Queued until `Loaded`. |
| `Leased` | A GPU lease is active. | Refused. |
| `Unavailable` | The last start or wake failed. | Refused. |
| `Shutdown` | The daemon is stopping. | Refused. |

Every request holds a `RequestPermit` carrying the epoch it was admitted under. The epoch
advances on `loading`, `block` and a manual-unload fence, so a permit from before a lifecycle
change is cancelled instead of reaching the new model. A routed switch's fence advances none:
it closes admission and owns no permit.

The fence's owner is the id stamped on its reservation, not the `Switching` text it writes.
**Every** writer of the state is fence-aware: `confirm_known_activity`, `unknown_activity`,
`RequestPermit::uncertain` and `retarget` record what they learned — the activity of the card,
the note admission carries, the target a policy update remembered — for the hand-back of the
reservation that owns the fence, **stamped with that fence's id**.

The hand-back of the fence that recorded them opens the endpoint the fence found and applies
them there. A `commit()` drops them, a late hand-back of a fence that is not theirs writes
nothing over them, and a state taken over drops them with the fence. The taker keeps its own
words, and the launch that follows a take-over reads the activity of the model it started, so
the switch that fell back to a launch leaves no refusal of a gone endpoint's activity behind.

A policy update or a lifecycle note that does not own the fence leaves it standing, a lease, a
stop, a launch or a wake that takes the endpoint over clears the token.

`reserve_manual_unload` is refused while a fence owns the state, with the control API's 409
`transition_busy` — once the endpoint is quiet: while a switch drains it, the unload is
refused `inference_busy` first.

Every hand-back leaves a valid owner and phase: no fence is stranded on a reason nobody owns,
and no endpoint is left `Stopped` under a token that outlived its reservation.

`reserve_manual_unload` closes admission and checks quietness under one lock, so no request can
start between the busy check and the teardown.

## Threading and locking

### Threads

The daemon's main threads:

| Thread | Started by | Ends |
| --- | --- | --- |
| Accept loop | `daemon::run_daemon` | On shutdown. Accepts without blocking, 50 ms poll. |
| Connection handlers, one per client, at most 64 | the accept loop | When the connection ends; joined at shutdown. Beyond the cap the daemon answers 503. |
| Lifecycle worker, exactly one | `ControlPlane::spawn_worker` | When the command channel closes. Catches job panics. |
| Snapshot refresher | `ControlPlane::spawn_refresher` | On shutdown, every 250 ms. |
| Exit watchdog | `spawn_exit_watchdog_until` | Joined at shutdown, every second. |
| Performance sampler | `daemon::sampler` | Joined at shutdown, every 2 s; every 0.5 s while a request is open or the backend says it works on one (NInfer's log: 0.25 s). |
| Energy sampler | `control_plane::energy::spawn_sampler` | Joined at shutdown (after the shutdown flag, woken at once), then the daemon flushes the ledger. Once a second; it never takes the Supervisor lock. |
| Gateway runtime | `GatewayPorts::new` | With the gateway. Two async workers; calls into the supervisor use `spawn_blocking`. A client connection is a task on it, at most 256. |
| Per launch: log watchers, readiness watcher, cache restore | `supervisor::start`, `readiness` | When the child's pipes close or the launch is cancelled. |

Style rule 6 asks that every thread has a stored `JoinHandle` or a documented
lifetime.

### The lifecycle lock and the published snapshot

All lifecycle state lives in one `Supervisor` behind one mutex, the lifecycle
lock. Every operation that changes which model runs takes it: switch, unload,
restart, mode change, leases, the watchdog, hibernation, the context probe. The
control plane keeps reads independent of that lock:

- Mutations go through `ControlPlane::submit` to the one lifecycle worker. The
  queue holds 8 commands; a full queue answers 503. A caller waits at most 120 s
  for the reply, then gets 503 with a note that the operation may still be
  running.
- Reads are answered from `published`, an `RwLock` around the last
  `PublishedSnapshot` (`control_plane::snapshot`): one typed value that a publish
  fills, holding the status, the model list, the runtime, the statistics, the
  board as the collector's `GpuDto` and the host, with the plane's own parts
  beside them and `events` and `telemetry` as documents.

  - A route serializes the one part it serves.
  - Two bodies are assembled from the parts at read time, and only those two:
    `/status` is the published status with the configuration, the transition and
    the worker's health attached to it, and `/dashboard` the published fields
    with the same three inside its `status` and the first two of them at its
    top. That document is assembled while the locks are held and serialized
    after they are released, and no part is written back into a text to be read
    again.
  - `/requests` (the request history), `/logs` and `/telemetry/history` have
    their own small stores.
  - The refresher rebuilds the snapshot every 250 ms and every mutation
    republishes it.
  - A read never takes the Supervisor lock, so `/status` and `/dashboard` stay
    responsive while a model loads or a cache is saved.
- A job that panics is caught on the worker. The caller gets a 500, the locks
  stay usable ([decision 0002](adr/0002-poison-recovering-locks.md)), and
  `status.degraded` reports `lifecycle_worker_panics` and the last panic.
- `/shutdown` and `/context-probe/cancel` are answered without the worker;
  `/shutdown` uses `try_lock_recover` for the supervisor so that it cannot wait
  behind a long operation.

### Lock order

Outermost first; a lock is never taken while one to its right is held. The
sources are the `//!` headers of the modules named.

- The Supervisor mutex is outermost, except that `ContextProbeManager::state` is
  taken before it (`context_probe`).
- Supervisor mutex, then `configuration` (a reload installs under both), then
  `transition`, which readiness shares (`control_plane`).
- Supervisor mutex, then `published`, then `llama_requests`, `telemetry_history`
  and `active_energy`, then the model history's locks (`control_plane`).
- Supervisor mutex, then the hibernation `State` mutex. That lock takes no other
  lock and runs only the injected clock (`hibernation`). The gateway takes it
  without the Supervisor lock: the routed switch's fence, `reserve_switch`, is
  taken by the gateway on the async side, and the guard that carries it into
  the one host call hands it back when that call has finished — a leader whose
  future is dropped mid-call leaves the attempt to that task
  (`inference_gateway::switching`). The lifecycle step a fenced
  switch starts takes it inside the Supervisor lock (`supervisor::gateway_host`),
  once per round, on a blocking thread, bounded by the `lock_budget` the
  gateway carries with the rest of its bound.
- Supervisor mutex, then the gateway's `listeners`, `connections`, `events`,
  `notices`, `peers`, `slots`, `counters` and `routing` cache, which are leaves
  (`inference_gateway`):

  - `peers` (which cap applies is read off the peer's **own** canonical address
    — `::1`, `127.0.0.1` and a mapped `::ffff:127.0.0.1` are loopback — and a
    non-loopback IPv6 peer is keyed on its **/64**, as is the body share in
    `budget`);
  - `slots` (the slot ledger's map of endpoints);
  - `counters` (the request counts per model, taken for one statement and read
    by the status under the Supervisor lock).

  - The ledger is taken for one statement and never across an `.await`; a
    request that waits for a slot sleeps between the takes, holding no lock
    while it does. Each round of that wait polls the gate through the claim's
    own permit (`is_current`: one leaf read of the hibernation `State`, taken
    for the statement and never held), which is what ends a waiter of a launch
    that moved past it at once.
  - The routing cache is taken for one statement and never across an `.await`;
    the host is asked for a fresh view on a blocking thread, and one refresh
    runs at a time. A routed request waits for that refresh, because it is
    admitted on the view it routed from; the port's own list does not —
    `read_list_view` starts the refresh as a task of its own and answers from
    the cache, and only a cache that was **never** published to waits, bounded
    by two seconds (`inference_gateway::routing`).
  - The body budget is an atomic counter for the whole, not a lock; its `held`
    map of per-address shares is a leaf of the same kind — taken for one
    addition or subtraction, and nothing under it takes any lock. On the host's
    preparation path that leaf is taken **inside** the Supervisor mutex, because
    the counted peak of a parse is charged by the host's step, which runs on a
    blocking thread under the lifecycle lock. No step under `held` waits for the
    lifecycle lock, for the network, for disk or for an `.await`, so the order
    is the documented one and the charge never deadlocks.
  - The switch's own leaves — `switches` (the attempt in flight per endpoint and
    model), `switch_backoffs` (when a target's switch last failed),
    `switch_fences` and `switch_starts` (the counts of tests) and `switch_limit`
    (the sliding window of switch-start instants, with **one** operation that
    checks and records under the single lock) — are leaves of the same kind
    (`inference_gateway::switching`, `inference_gateway::switch_limit`).
  - The head policy (`inference_gateway::auth`) is not a lock: an `Arc` built
    once by the daemon, read per request. The bearer token lives in it, in the
    OS keyring (credential `gateway-token`, `daemon::gateway_token`) and in the
    memory of the run that **read** it, or generated and stored it on the
    keyring's own "no such item" answer. A keyring that could not be asked, and
    a store that failed, leave the policy with **no token at all** and the port
    answering 503 to everyone. And in nothing a client, an event, a log, a
    `Debug` or a `Display` can read.
  - None of these is held across the routed switch, and the switch costs no
    thread on the lifecycle lock while it waits. The fence and the drain are
    leaf reads of the hibernation `State` on the async side, slept on at 20 ms,
    and the host is called once per round, on a blocking thread, only when the
    endpoint is quiet under its fence. The fence token is a value that crosses
    that one `spawn_blocking` boundary. No lock and no guard of the gate is held
    across an `.await`, and a round the host answered `Waiting` to waits
    `switch_retry` (250 ms), clamped to what the switch's bound has left, before
    the fence is taken again. A round that starts at the bound asks the host
    nothing.
- A launch's `StartupProgress` lock, then `transition`: `StartupProgress::publish`
  writes the phase under its own lock (`readiness`).
- The energy ledger's `writer`, then its `state` (`energy`):

  - `writer` serializes the writes of the ledger's files (a flush, a
    compaction, the tariff) and is held across them, as the model history's
    writer is;
  - `state` is a leaf, never held across file I/O, and the plane copies what it
    needs from it (`Facts`) before it takes `published`.
  - The sampler thread takes neither the Supervisor lock nor `published` for
    writing.
- Leaves held for one statement: `host_cpu`, `load_progress`, `events`, `logs`,
  `last_panic`, `EngineBuilds::cache` and `EngineBuilds::schedule`
  (`backends::builds`). The last two are never held across a stat, a read, a
  probe or each other.

  - A reload only asks the engine builds to refresh, once its parse is accepted
    as the newest and inside the block of `configuration` that stages it (the
    request is handed over in a few statements, so the catalogs reach the builds
    in the order the plane accepted them), and returns.
  - One background thread reads the rules, one pass at a time, and a request
    that arrives during a pass replaces the one waiting; a thread that cannot
    start drops what waited behind it, and a pass that panics hands what waits
    to a new thread.
  - That thread asks the supervisor with `try_lock` right before it starts a
    process, and gets "serving" while a model runs or starts, a GPU lease or a
    context probe holds the card, a lease's model waits to reload, or the daemon
    is shutting down, so it never waits for the Supervisor lock either.
  - `build_for` only reads memory, so a launch plan can ask for a build under
    any lock.

A section that writes several fields computes first and assigns after, so that a
panic between the two leaves the old, consistent state (`hibernation`). The one
reverse case is `RequestPermit::drop`, which releases the permit before it reads
the clock.

### The exception: slow work under the lifecycle lock

Style rule 2 forbids holding a lock across file I/O, a network call, DNS or an
`.await`. The Supervisor mutex is the documented exception: stopping a model,
saving and restoring its cache, waiting for device memory and spawning the
replacement are the lifecycle work, and they run with the lock held so that no
other lifecycle operation can interleave. Each step has a bound of its own, but
nothing caps their sum. A daemon shutdown (`Supervisor::shutdown`: `stop_child`,
then `stop_approval_child`) runs these steps, in order:

| Step | Bound | Where |
| --- | --- | --- |
| Performance checkpoint of a backend that times its requests | at most five reads of 250 ms each | `checkpoint_performance_session` |
| Prompt-cache save of a model that is ready | `prompt_cache_timeout_ms` for the slot request: 30 s by default, no upper limit. With `prompt_cache_writeback`, a staged capture that fails first (engine check up to 2 s, headroom wait up to 5 s, then its own slot request) is followed by the synchronous save: up to twice the timeout plus about 7 s | `save_prompt_cache`, `capture_launch` |
| Wait for a prompt-cache restore still in flight (a launch that is not ready yet, so it does not add to the save) | the same timeout plus 1 s | `wait_for_cache_restore` |
| Native shutdown request (Strata, PolyStrata) | 25 s | `HttpShutdown::timeout` |
| Termination of the model server's process group, and of the workers it started outside it | 2 s grace (the workers' grace ends with it when the leader is terminated), then up to 60 s for the killed process to be reaped; past that the background reaper owns it and the stop counts as done; the workers that were killed are looked for up to 1 s more | `TERM_GRACE`, `KILL_REAP_BOUND` in `process_lifecycle`, `SWEEP_SETTLE` in `process_lifecycle::family` |
| The workers of a model after its termination, in particular after a native shutdown that ended the leader without a signal (Strata, PolyStrata) | SIGTERM, then 2 s from the end of the termination, then SIGKILL and up to 1 s to see them gone; nothing when none runs | `WORKER_GRACE` in `supervisor/stop.rs`, `SWEEP_SETTLE` in `process_lifecycle::family` |
| Wait for device memory, only when a staged cache write follows (`prompt_cache_writeback`) | 60 s, then the shutdown goes on | `finish_staged_stop`, `GPU_RELEASE_DEADLINE` |
| Termination of the approval sidecar's process group | 2 s plus up to 60 s again | `stop_approval_child` |
| A pending cache write | cancelled and joined | `finish_prompt_cache_write` |

A switch does the same stop, also waits up to 60 s for device memory, and then
spawns the replacement. It reads the `@credential:` values of the replacement's
environment before the stop. The worker routes that replace the running model
(`/switch`, `/mode`, `/restart`, `/fallback`) read them before they take the
lock, so the keyring never holds the Supervisor while the old model serves; a
switch called with the lock already held reads them under it, still before the
stop.

Every stop drops the secrets of the launch it stops. A stop that the type system
says is followed by a restart of that same model hands them over instead:
`supervisor/stop.rs` has one entry per intent — `stop_child` and
`stop_child_for_restart`, `stop_approval_child` and
`stop_approval_child_for_restart`, `stop_primary_and_approval` and
`stop_primary_and_approval_for_restart` — never a flag.

The entry that says a restart follows hands the value on: for the primary it
returns `KeptSecrets` — the model the secrets were read for, with the
`SecretEnv` beside it — and the caller passes it into the launch that restarts
the model. For the sidecar, whose restart is not the launch its own stop is
part of, the entry parks the value in the side's slot
(`ManagedModel::parked`) and the sidecar's next start takes it out into its own
launch.

The launch uses it only when it is a launch of that model and the value covers
the credentials the command names (`KeptSecrets::into_secrets_for`). That is
what leaves the lease that ends, the wake, the probe that restores the model,
the sidecar that comes back and a `/stop` of the model that is the fallback
with zero keyring reads. A carried value naming another model is dropped, so a
fallback to a different model reads its own credential.

A catalog reload (`Supervisor::replace_config`) forgets everything, because the
catalog the values were read for is gone.

- `Supervisor::forget_all_kept_secrets` is what that reload, the daemon's own
  stop, and the `/unload` of a model that is not running use: stops that must
  also clear what an earlier stop parked for a restart that will not come — a
  lease reload, a sleep wake, a probe's restore.

The starts that read the keyring themselves, under the Supervisor lock, are these
and only these: all of them when they spawn, the last two before the stop.

| Which start | Why it has nothing kept | Where |
| --- | --- | --- |
| the first start of a model: the model the daemon loads at start, a model that has never run | nothing was installed to keep | `Supervisor::launch_secrets` |
| the first start of the approval sidecar | a sidecar that is not running has no stop that hands anything over | `Supervisor::launch_secrets` |
| the fallback model, when it is not the model that was just stopped or died: the fallback after a failed spawn, and `/stop` of a model that is not the fallback | a carried value names the model it was read for, and a launch of another model drops it | `KeptSecrets::into_secrets_for` |
| the next start of a model whose previous start took the kept value and then failed to spawn | the start moved the kept value out before the spawn, and the failed spawn dropped it | `Supervisor::launch_secrets` |
| the next start of a model after a catalog reload | the reload cleared what the slots kept and what a stop had parked | `Supervisor::forget_all_kept_secrets` |
| the next start of a model after a plain stop: `/unload`, `/stop` that brings up another model, the daemon's own stop, a stay-stopped exit, a recovery whose fallback cannot start, a lease reload cancelled or given up | that stop dropped what the launch kept, and the reload it would have carried is gone; the model itself reads at a start that reads before the stop | `Supervisor::stop_child`, `Supervisor::forget_all_kept_secrets`, `Supervisor::read_before_stop` |
| the approval sidecar after a GPU lease, a sleep, or its own death | only a stop of a running sidecar hands over for the sidecar that comes back; a lease and a sleep stop the primary and end the sidecar's launch, and a death is reaped | `Supervisor::stop_primary_and_approval_for_restart`, `Supervisor::reap_exited_approval` |
| the fallback after an unexpected exit, including the one that is the model that died | the reap of that death drops what its launch kept, and a process may have died because its credential was rotated or revoked | `Supervisor::reap_exited_model`, `Supervisor::read_before_stop`, before the stop |
| a switch called with the lock held whose catalog changed, or whose request is not the one the route prepared | the secrets the route read do not fit the plan built inside the lock | `Supervisor::read_before_stop`, before the stop |

| Step | Bound | Where |
| --- | --- | --- |
| Credential reads of a start (`secret-tool` on Linux), shared by all the values of one launch | 10 s in all; past it `secret-tool` is killed with its process group and the start fails with an error that names the credential | `SECRET_TOOL_TIMEOUT`, `SystemKeyring`, `LaunchPlan::materialize` |

`Running::stop` takes the same lock, so a Quit that arrives
during a switch first waits for that command to finish.

The worst case is therefore a sum, and it can pass the tray app's `QUIT_TIMEOUT` of
150 s. A default 30 s save and two full terminations of 62 s each (the model and
the sidecar) already come to 154 s, a native shutdown adds up to 25 s, and a larger
`prompt_cache_timeout_ms`, a failed staged capture or a Quit during a switch adds
more.

Typical stops take seconds; the long cases need a large cache or a kernel
that is slow to give a killed process back. `QUIT_TIMEOUT` is the tray's deadline for the daemon, not a
bound on the stop. When it passes, the tray kills the model server and sidecar
process groups named in the last status and then the daemon (for a daemon it
attached to, it kills nothing and reports that the daemon did not shut down within
150 s).

Work in progress at that moment is cut short, and a prompt-cache save is
the costly case: it deletes the model's previous snapshot before it asks the
server to save (`claim_entry`), and an interrupted save leaves a file with no
fingerprint that is never restored, so the next start of that model is cold. The
final model-history flush at the end of `Running::stop` does not run either.

Because the lock can be held for that long, code that must not wait does not
wait for it:

- readers use the published snapshot;
- the refresher, the backend observer and the gateway's `refresh_readiness` use
  `try_lock_recover` and skip the tick when the lock is busy; the refresher then still
  publishes the card, the memory and the processor's power (`control_plane::busy`);
- the watchers, which run during a switch, update `StartupProgress` and
  `transition` and never take the Supervisor lock; `readiness` is a lower layer
  than `supervisor` and cannot reach it.

Everything else that holds a lock follows rule 2: it copies what it needs,
releases the lock and then does the I/O.

## Error model

Errors are `thiserror` enums with `Display`, `source()` and `From`. No
`Result<_, String>` crosses a module boundary, and no code branches on error
text ([decision 0003](adr/0003-typed-errors.md)). The migration is complete:
every module returns its own error type, and the style gate's string-error
ratchet is empty.

- **What is typed:** the control client and request parsing in `protocol`,
  `http_lite`, the electricity checkpoint, and five groups of modules:
  - the foundation: command-line arguments (`ArgsError`), IPC paths and
    connections (`PathsError`, `IpcError`), backend names and artifact checks
    (`UnknownBackend`, `ArtifactError`), the catalog and its loader
    (`ConfigError`, `HookError`, `ConfigEditError`), launches (`LaunchError`,
    `RequestLogError`). Runtime modes (`ModeError`), `doctor`
    (`DoctorError`), credentials (`CredentialError`) and the hibernation
    preferences (`PolicyError`), and the telemetry and its history
    (`PerformanceError`, `HistoryError`), which carry a stable wire `code()`
    beside the `Display` text;
  - the runtime: spawning (`ProcessError`), the shutdown handlers
    (`SignalError`). GPU and NVML reads (`GpuError`), power-profile holds
    (`HostPerfError`), health probes (`ReadinessError`), a backend's native
    shutdown (`ShutdownError`), the prompt cache and the conversation archive
    (`CacheError`, with `SlotCacheError` for the backend's side). Request
    admission (`AdmissionError`), the public listeners and the gateway's
    answers (`ListenError`, `GatewayError`), the context probe (`ProbeError`,
    `GgufError`) and the lifecycle itself (`SupervisorError`);
  - the control path: reading a request off the socket (`RequestReadError`),
    serving a connection (`ConnectionError`), the lifecycle worker
    (`SubmitError`) and the last-model file (`RememberError`);
  - the daemon itself: its start-up, serving loop and shutdown (`DaemonError`,
    with `BindError` and `LockError` for the control socket and its lock);
  - the front ends: the command line (`CliError`), the tray and headless app
    (`AppError`), the terminal UI (`TuiError`) and the product services
    (`ProductError`, which wraps `StorageError`, `CatalogError`, `ArchiveError`
    and `RecipeError`). The text of each is the user-visible message, so a
    converted error keeps exactly the text it replaced as its `Display`; the
    tests pin it, and `tests/cli_error_output.rs` pins what the real `ib`
    prints and the status it exits with.
- **How an error shows its cause.** A variant that wraps a cause is either
  `#[error(transparent)]`, which only forwards (a reporter that walks `source()`
  prints the cause once), or its message interpolates the cause (`{source}`,
  `{0}`), so that `Display` is the whole story. The command line, the control API
  and the event log print `Display` and nothing else, and `source()` is there for
  code that matches on the cause. `tests/test_error_display.py` reads every
  `thiserror` enum and fails on a variant that does neither.
- `product` is public API, so its errors name no type that is private to the
  crate: an error from another layer is kept whole in a `Cause` (the one `ControlError`
  uses, re-exported as `product::Cause`), and
  `IdentError` is public because the product carries it. A reply with a status
  the caller does not accept is one type, `http_lite::StatusReply`, which the
  backend facade (`HttpError::Status`) and the control client
  (`ClientError::Status`) both carry. The only strings left in a signature are
  `Result<_, String>` helpers of tests.
- **At the control boundary** `ControlError` names five categories, and
  `ControlError::status()` gives the HTTP status a client sees:

  | `ControlError` | Status |
  | --- | --- |
  | `RequestValidation` | 400 |
  | `LifecycleConflict` | 409 |
  | `ShuttingDown` | 503 |
  | `Launch` | 502 |
  | `Io` | 500 |

  The reply body is `{"ok": false, "error": "<text>"}`
  (`ControlError::reply`). The status is a function of the category, never of
  the text, as `GatewayError::status()` is for the gateway. Four of the five
  categories carry the typed error of the module that raised the failure, kept
  whole as a `Cause`: its `Display` is the `error` field and its `source()`
  chain stays reachable. `From<SupervisorError> for ControlError` picks the
  category of each lifecycle failure. A call site that always answers with one
  category chooses it itself: waking a hibernated model answers `502` whatever
  failed, and a stop that fails while a switch starts answers `500`.
- **Where each failure goes:** a failure is returned, or logged to the event log
  (`kind`, `severity`, `message`, model, pid, duration). The kind and the
  severity are the enums `telemetry::EventKind` and `EventSeverity`, so a
  producer cannot invent a word and a reader matches the same variants. The
  other states the code branches on are enums too: the prompt-cache outcome
  (`prompt_cache::CacheState`), how a hibernated model comes back
  (`hibernation::RestoreMode`) and why admission is blocked
  (`hibernation::BlockReason`), and the context probe's case, run and active
  statuses. A `let _ =` or `.ok();`
  carries `// best effort: <reason>`. A cache failure is recorded and never
  fatal to a switch; a GPU release timeout is recorded and the start goes on; a
  pre-start hook failure is recorded and the start goes on.

## Unsafe policy

`unsafe` code and raw `libc` or `windows-sys` calls belong under `src/platform/`,
behind safe functions with one signature per API. A cross-platform API is
declared once in `mod.rs` and implemented in `unix.rs` and `windows.rs`;
`platform::process` carries a compile-time check that the two signatures agree.
Outside `platform/` a module calls those functions and writes no `unsafe` of its
own. That holds for all production code, and check 4 of `tests/test_style_gate.py`
keeps it so; the only `unsafe` elsewhere is in test fixtures (`testkit`, the
integration tests), which follow the same comment rule.

Each `unsafe` block is one call or one invariant, preceded by `// SAFETY:` that
names the invariant the caller upholds, not what the call does: pointer validity
and lifetime, buffer length, NUL termination, who owns a descriptor or handle,
async-signal-safety in a `pre_exec` closure, and that the PID guard
(`kill_target`) ran before a signal. An `unsafe fn` states its contract in a
`# Safety` doc section, and an `unsafe impl` carries a `// SAFETY:` comment.

Two checks hold this. `undocumented_unsafe_blocks` is denied crate-wide (as is
`unsafe_op_in_unsafe_fn`), on every clippy target. The Linux clippy run cannot
see `cfg(windows)` code, so `test_unsafe_blocks_each_have_a_safety_comment` in
`tests/test_style_gate.py` reads the source text of `src/` and `tests/` and
requires the same comments there. A Windows kernel handle (a process, thread,
job, snapshot or token) is owned by `platform::windows::OwnedHandle`, which
closes it on drop, so no call site pairs a `CloseHandle` with every early return.

Process signalling follows the same boundary. All signalling lives in
`platform::process` (`OwnedProcess::signal`, `ProcessHost::terminate`,
`signal_group_if_same`). A PID read from JSON, a file or a socket is never
signalled without an identity check, and a spawn is always owned.

So do process calls and operating-system facts. A `Command` is run by one
of these:

- `platform::process` (`spawn_owned`, `OwnedProcess::wait_with_output_within`
  for a short-lived helper under a deadline and a 1 MiB output cap, such as
  `secret-tool` and `nvidia-smi`, `spawn_detached` for the windows the user
  asked for);
- `process_lifecycle` (backends, and the spawn queue that `gpu` forks
  `nvidia-smi` through, which hands the child to the same bounded runner);
- or the one protected runner of `host_performance`, which forks on its main
  thread and says why.

`process_lifecycle::backend_process` is the one place a launch command becomes
a process, with its `@credential:` values replaced by the secrets
`LaunchPlan::materialize` read for it, for the model, the sidecar, a context
probe and `ib launch`. A resolved secret lives only in `SecretEnv`, which has
no `Display` and whose `Debug` prints variable names; a plan, an event, an
identity and an error never hold one.

A fact the kernel serves as a file (a process's start time, name, group and
read counter, the boot id, the memory of the host, the sysfs root, the
controlling terminal) is a function of `platform::process`, `platform::machine`
or `platform::tty`, with one signature for both systems.

Check 8 of `tests/test_style_gate.py` fails on a bare `.spawn()`, `.output()`
or `.status()` on a `Command` outside `src/platform/` (the ratchet
`BARE_PROCESS_CALLS` holds the protected runner and its reason), and check 9
on a string literal that names a path below `/proc`, `/sys` or `/dev` there
(`OS_PATH_LITERALS`, empty).

## Accepted residual risk: the socket's creation mode

`UnixListener::bind` creates the control socket with the process's umask, and
`prepare_daemon_listener` (`src/daemon/listener.rs`) sets mode `0600` right
after. During that gap the file has the umask's mode.

This is accepted because the socket is not reachable in the gap. The daemon
creates a missing runtime directory with mode `0700`, and for a directory it
just created it forces `0700` and checks that the effective user owns it. A
directory in a per-user default location (`$XDG_RUNTIME_DIR/inference-brain`,
`/tmp/inference-brain-<uid>`) is checked whether it was just created or not and is
refused, not repaired, when it is a link, another user's or open to the group or
others (`platform::fs::ensure_user_dir`). Connecting to a Unix socket needs search
permission on the directory as well as write permission on the socket, so another
user cannot reach it. The daemon lock file is created `0600` with `O_NOFOLLOW`.
On Windows the protected DACL of the parent directory plays the same role.

An existing directory chosen with `--socket` (or `INFERENCE_BRAIN_SOCKET`, or `socket` in
`app.toml`) is judged by the daemon through the opened descriptor (`platform::fs::ensure_named_dir`).
A link, a directory of a user who is neither the caller nor root, and one the group or others can
write to without the sticky bit (as in `/tmp`) are refused, and nothing in them is changed. A
mode that others can read or search is accepted: connecting still needs write permission on the
socket, which is 0600. The clients check the other side of the connection: the user id of the
process that serves the socket must be the caller's or root's.

## Planned structural work

The consolidation tidied the code without redesigning it. Four structural debts
were left on purpose and are planned; each is the next step of a structure that is
already half there, and none changes behavior.

- **`Supervisor` is one state bag.** 30 fields sit in one struct, 28 of them outside
  a test build, and its methods are spread over twelve `impl Supervisor` blocks, one per
  file of `supervisor/`. They share one privacy scope, so the split by file does not limit
  which fields a responsibility may touch. Four groups have left; the fields of
  each are private to that file:

  - the GPU lease state, which is `LeaseState` (`supervisor/lease.rs`) held as
    `Supervisor::lease`;
  - the hibernation, admission and conversation state, which is `SleepState`
    (`supervisor/hibernation.rs`) held as `Supervisor::sleep`;
  - the performance state with the per-side host-performance leases, which is
    `PerformanceState` (`supervisor/performance.rs`) held as
    `Supervisor::performance`;
  - the recovery state, which is `RecoveryState` (`supervisor/recovery.rs`) held as
    `Supervisor::recovery`.

  - A method that
  touches only them is a method on that struct; one that also touches another group
  stays on the `Supervisor` and reaches them through `self.lease`, `self.sleep`,
  `self.performance` or `self.recovery`, and a reader in another file of
  `supervisor/` gets a small method rather than the field.
  - For the sleep, performance and recovery state that rule reaches its own file
    too: no code outside `impl SleepState`, `impl PerformanceState` or
    `impl RecoveryState` reads or writes a field of it, and the lifecycle paths of
    those files ask for what happens by name.
  - `hibernation.rs` has `adopt_gateway`, `set_policy`, `reserve_sleep`,
    `begin_capture`, `settle_archive_wake` and `begin_automatic_wake`.
  - The performance session and profile of a launch are installed and cleared
    whole (`install_launch`, `clear_launch`).
  - A power-profile lease leaves the state at the end of its launch: retired into
    a watch on the process it bound, or dropped when the stop found no process,
    and that drop is what releases the hold (`install_primary_lease`,
    `retire_primary_lease`, `park_primary_lease`, `retire_parked_leases`,
    `install_sidecar_lease`, `retire_sidecar_lease`).
  - `recovery.rs` notes an attempt on the clock that gates the next one
    (`note_attempt`, `in_backoff`), arms a recovery and settles it with what it
    did (`arm`, `armed`, `fell_back`, `recovered_by_fallback`,
    `recovered_by_staying_stopped`), and an unconfirmed staged stop owes its
    release in one step (`stop_left_release_unconfirmed`,
    `host_group_resolved`).
  - The state that only ever changes together changes in one of those operations.
  - None of them holds a wire type: the recovery state keeps the domain
    `RecoveryRecord` and its two domain enums, and `views` turns that into the
    `RecoveryDto` the status carries.
  - The two view caches (`models_cache`, `stats_cache`) are not among those
    groups: they belong to `views`, which builds wire types by design, and they
    hold the cached `ModelsDto` and `StatsDto` beside the text and the revision of
    the list.
  - The group that belongs in its own type, with the methods on it: the launch
    bookkeeping of each side.
- **Two parts of the `GET` snapshot stay documents.** Every read route has its
  DTO (`/status`, `/models`, `/gpu`, `/host`, `/logs`, `/runtime`, `/stats`,
  `/gateway` (the public port's address, auth mode and exposure — never its
  token) and `/context-probe` in `protocol`, `/events` and `/requests`
  in `telemetry::wire`), and its producer builds the DTO.

  - `ControlPlane::published` is one typed `PublishedSnapshot`
    (`control_plane::snapshot`) that a publish fills once. Each route serializes
    its part of it: the supervisor's parts arrive from
    `Supervisor::control_snapshot`, the observer writes its slots, the
    collector's `GpuDto` and its load progress into the same value, and the
    hibernation status publishes the domain `ArchiveUsage` (`hibernation`) that
    the view turns into `CacheUsageDto`.
  - Two parts keep a `Value`, each for a reason of its own.
  - `telemetry` is a document three parties write over its life, and which of
    them writes a key first decides where that key stands.
  - `protocol::telemetry` merges the keys of the publisher and the observer into
    the supervisor's `PerformanceSnapshot`, and the ledger of a launch's energy
    removes the keys a new set of windows has not got.
  - The plane's ledger of finished requests adds `request_history`, the last 240
    requests of the launch, beside the `recent_requests` of the last 32 it
    publishes with every poll.
  - `events` is the event log's own document, whose type borrows the text of the
    log (`telemetry::wire`), which is what outlives the call that read it.
  - The board sample is the collector's `GpuDto`, typed the way the collector
    builds it, so the observer never parses the text of its own sample.
  - The terminal dashboard keeps those two, and the raw log store, as documents
    for the same reason.
  - The request bodies (`switch`, `lease`, `mode`, `context-probe`) are typed
    already, and `/telemetry/history` is the ring's own document
    (`telemetry_history`).
- **`control_plane` is one file of over 2,700 lines.** The slot tracker, the host
  CPU reader and the I/O progress belong beside the observer in separate modules,
  as `context_probe`'s are.
- **`product` is typed as JSON.** `ProductSnapshot.status` is an `Option<Value>`,
  `ControlAction::Request` is a raw method, path and body,
  `ControlAction::ManualMode` carries a `Value`, `ProductAction::FindInstallPlan`
  names its backend as a `String`, and `pub use types::*` exports every type. The
  desktop front end that will consume this API needs a typed status and action
  surface and a narrower export list.

The adapter trait now replaces the launcher dispatch; the product recipes are
still a match on the kind (see [Add a backend](#add-a-backend)).

## Checklists

### Add a backend

`backend_kind::sample` declares the request spelling used to disable thinking for
the short visible-answer diagnostic. Each capability row names that spelling;
`product::service::sample` reads it from the registered model's backend. These
defaults affect only the test request and never edit the saved model profile.

Today a backend is touched in four places. A later step will replace the product
recipes with the adapter as well.

1. **`backend_kind`.** Add the `BackendKind` variant, its serde name, `as_str`
   and its entry in `BackendKind::ALL` in `src/backend_kind/mod.rs` (`FromStr`
   and the product's backend list read `ALL`). Add the artifact arguments in
   `artifacts.rs` if the backend validates any.
2. **`capabilities` and `EngineSpec`.** Add the `<KIND>_CAPABILITIES` const
   (`src/backend_kind/capabilities.rs`; its `profile` is the `<KIND>_PROFILE` of
   `src/backend_kind/profile.rs`: the cards it needs, what it is built to be fast
   at, which models it reads, which the first-run recommendation reads):

   - shutdown;
   - slots;
   - prompt cache;
   - parallel slots: the flags that set the count, its single-slot value and
     limit, what the engine runs when none is stated, whether a request can be
     sent to one slot. What the server does with a request that finds every slot
     busy (`Overload`) and what turns off while several slots run (`disables`:
     the slot-save prompt cache, which `prompt_cache` then neither saves nor
     restores);
   - how the context is shared between slots (`SlotContext`: divided, pooled,
     replicated, or not divided; the policies it offers are `SlotContext::offers`);
   - artifact policy;
   - telemetry (a `TelemetryStrategy`: a source, or `Unavailable` with the
     reason as data, never neither);
   - process group;
   - whether its weights sit in VRAM and whether it offloads layers.

   - Under it add the
   `<KIND>_SPEC` static: engine family and variant, label, how a launch is
   known to serve (`ReadinessSpec`: the health endpoint to poll, or the log
   markers and the start deadline of an engine that is read from its log), the
   artifact arguments, the listen flags and the launch hooks (the flags the
   supervisor adds). Also add the `telemetry_schemas` of its request log if its
   telemetry reads a versioned one (a log of any other version is refused, so a
   changed wire contract is not priced wrongly), and, once the backend has any,
   its `features` rules and the `qualified_versions` it has been tried with
   (`backend_kind/features.rs`; `backends/builds.rs` reads them).
   - Its `knobs`: one `KnobDecl` per setting field, listing every spelling of
     its flags and the rule for its value (`backend_kind/knobs.rs`). A row says
     whether the first, the last or every occurrence counts, which spellings
     switch it off, and what it reads when nothing states it, the words of the
     typed profile it spells differently (`words`) and whether the server
     applies its occurrences in order together with the other `ordered` fields
     of the knob.
   - The launch plan reads them against the sources of the launch
     (`launch/knobs.rs`); a flag no row lists has no reading and is never
     refused by the rows.
   - The constraints between options are `rules` (`Rule`, R-01 to R-18): data in
     the same module as the rows, a finding on a reading and a refusal on a
     typed knob.
   - An adapter that does refuse what it does not list
   (the Strata kinds) reads its option table from the rows, judges each value by
   the rule of its row and takes the options the launcher sets itself from
   `reserved`.
   - What the engine reads on the **request**, and the start arguments that would
     fix that value for every request, are `request_fields` on the capabilities
     (R-13, vLLM's `thinking_token_budget`): an adapter calls
     `backends::common::reject_request_fields`, which reads the declaration for
     the row, the preset and the request, and the public port forwards a client's
     own field and injects none.
   - An engine family with variants (Strata and its `poly` variant, PolyStrata)
     declares a `variant_rule`: the feature whose presence in a runtime makes its
     build that variant, which the prober reads into `EngineBuild::variant` and
     `ib doctor` compares with the kind of each catalog row (a disagreement is a
     `note:`, never a refusal).
   - `/models` publishes the family as `engine_family`.
   - A kind whose record would only grow `capabilities.rs` declares it in a file
     of its own (`backend_kind/edge0.rs`: Edge0's table, spec, artifacts and its
     `inspect` check, which `launcher::inspect` runs before a start).
   - `backend_kind/basalt.rs` is Basalt's, whose model is one `.basalt` file
     named after `serve` (`model_position`, no model option and no additional
     artifact) and whose fit is the Pack rule over what a row states, the parts
     of the pack itself being unreadable here.
   - Give `BackendKind::spec()` (`src/backend_kind/engine.rs`) its arm.
     `capabilities()` reads `spec().caps`.
   - A difference between backends is a field here, never an `if` at a call site.
3. **Adapter.** Add `src/backends/<name>.rs` with `build_command`, declared in
   `backends/mod.rs`. Declare the server program as a `PROGRAM: ProgramSpec`
   (`src/backends/program.rs`) and return it from `EngineAdapter::program`:

   - the file `names` (the first is the one a person is told to look for);
   - the `hosting` (`Hosting`: a native executable or the interpreter of a
     Python environment);
   - the `runtime_dir` an adopted registration keeps (`RuntimeDir`);
   - the `files` that state its version (`VersionFile`, read before any process
     is run);
   - how the program names its version when no file does (`VersionRead`;
     `Unread` for an engine that must never be started for it).
   - `product::locate_runtime` and `product::engine_version` read this
     declaration, never the kind.
   - Use the shared steps in `backends/common.rs` and keep launch arguments in
     the order the real server expects. Pin the arguments and the refusals in
     `src/backends/tests.rs`.
   - Register it in `src/backends/adapter.rs`: an `EngineAdapter` type pairing
     the kind's `BackendKind::spec()` with `render`, and its arm in
     `adapter(kind)`.
   - An adapter asks `RenderInput::typed_knobs` for the arguments of the row's
     typed knobs (`launch::resolve::typed_row` over the profile with its
     `sampling.preset` expanded by `runtime_modes::overlay`), which refuses by
     name a typed knob the engine has no option for, and puts them before the
     row's raw ones. `launcher::build_command` reaches it through that registry.
   - An adapter that leaves part of a source out and says so is a type of its
     own and implements `EngineAdapter::passed_on` (vLLM's `VllmAdapter` and
     llama.cpp's `LlamaCppAdapter` do): it names the arguments it passes on of
     the row, the preset and the request, and the notes for what it leaves out.
   - The command that asked for the plan prints as `note:` lines only the notes
     that are output on purpose (`PrecedenceNote::is_printed`: vLLM's);
     llama.cpp's stay on the plan.
   - One that takes an option out of every source and writes it itself, without
     a note (NInfer's `--max-context` and `--kv-capacity`), implements nothing:
     the value of a lower source that lost reads as a `dropped` knob reading.
   - A backend whose telemetry needs something of the launch (NInfer's request
     log) is a type of its own too and implements
     `EngineAdapter::prepare_telemetry` (`NInferAdapter` hands the launch to the
     hook in `backends/ninfer/telemetry.rs`); the default adds nothing and the
     session polls the endpoint the backend's telemetry strategy names.
4. **`product/recipes.rs`.** Add the kind to the artifact-description match.
   `support_matrix` lists `BackendKind::ALL`, so the desktop product lists it.

   - The Windows PolyStrata and NInfer archive recipes live in
     `product/recipes/windows_optional.rs` and use the shared download,
     validation and registration path.
   - Edge0's is `product/recipes/edge0.rs` (upstream's Windows binary release
     and the cuBLAS wheel, with the pinned-ZIP helpers of `windows_optional`).
   - Basalt's is `product/recipes/basalt.rs` (the release archive on both
     systems, the CPython the Strata recipe carries as `python/`, and the CUDA
     13 runtime DLLs app-local on Windows; the card of compute capability 12.0
     is asked for by `windows_optional::require_card` before any part is
     fetched).
   - `product/recipes/windows_python.rs` supplies the FreeToken and vLLM Windows
     locks and portable CPython pins.
   - `archive::python_env` installs the locked packages into the staged
     interpreter.

The compiler finds the exhaustive matches: the adapter registry, the product
recipes and a test helper in `supervisor`. Then add a starter or example catalog
row with `backend_kind` ([configuration.md](configuration.md)) and the support
statement in [backend-installers.md](backend-installers.md).

If the backend reports its own numbers, then add a `TelemetryStrategy` (the one
list of telemetry sources), its source name and its parser in `performance`:

- An engine whose figures Inference Brain does not read declares
  `TelemetryStrategy::Unavailable(TelemetryGap)` with a reason instead, and
  `backend_kind::telemetry_tests` fails a kind that declares neither.
- An endpoint the daemon polls is `PreparedPerformanceSession::polled(strategy)`
  plus an arm in `observe_polled`.
- A file it follows gets a collector of its own.

### Add a control route

1. **Request and reply types** in `protocol` (`requests.rs` for a body,
   `status.rs` or `models.rs` or a new file for a reply), parsed once at the
   edge. Add the call to `ControlClient`.
2. **Handler.** A read that the snapshot can answer goes into
   `ControlPlane::read` (`src/control_plane/mod.rs`), with its data added to
   the published snapshot. A mutation goes into `control_protocol::mutation`,
   which runs on the lifecycle worker; add the path to `needs_installed_config`
   if it acts on the installed catalog. Keep the logic in a module beside
   `control_protocol/mod.rs`, as `conditional_unload.rs` does.
3. **Errors** as a typed error of the module, wrapped by the `ControlError`
   category the route answers with (`ControlError::request_validation`,
   `lifecycle_conflict`, `launch`, `io`), so the status follows from the type.
4. **Docs:** [control-api.md](control-api.md). `tests/test_docs_drift.py` fails
   on a handled route that the reference does not list. If the route is handled
   in a function that `ROUTE_FUNCTIONS` in that test does not name, add the
   function to the list.
5. **Tests:** a wire test beside `src/protocol/wire_tests.rs`, and the golden
   documents in `tests/fixtures/protocol/` when a body changes (see the [testing
   guide](#testing-guide)).

### Add an environment variable

1. Read it once, at the edge, in the module that owns the setting, and pass the
   value down. Precedence is environment, then the local overlay, then the
   user catalog, then the catalog.
2. Decide what an empty value means and write it in the "Empty values" part of
   [configuration.md](configuration.md#empty-values).
3. Document it in the tables of [configuration.md](configuration.md#environment-variables).
   `tests/test_docs_drift.py` fails on a variable the code reads and no document
   under `docs/` names. A variable only test code reads goes into its
   `TEST_ONLY_ENV`, with the test that reads it.
4. If the launcher script reads it, add it to the script's usage text.

### Add a catalog field

1. Add the field to the raw row in `src/config/mod.rs` (`RawModel` or the
   settings struct; both reject unknown keys), then to `ModelConfig` or
   `Settings` and to `parse_config`, with its default and its validation.
2. If a machine overlay may set it, add it to `host_config`.
3. If it changes the launch, read it in the adapter or in `launcher`; if it is
   backend-specific behaviour, make it a capability instead.
4. If the desktop edits or shows it, update `product/catalog.rs` and
   `product/types.rs`. If `GET /models` carries it, update the model rows built
   in `supervisor::views` and typed in `protocol::models`, and the golden
   documents.
5. Document it in the table of [configuration.md](configuration.md#catalog-reference),
   with its type, whether it is required, its default and its meaning, and in the
   starter catalog or `examples/` if it belongs there. `tests/test_docs_drift.py`
   fails on a key the raw struct accepts and the table lacks, and on a Required
   column that disagrees with the struct. Machine paths never go into the
   committed catalog.

## Testing guide

The gate is local. `scripts/check.sh` runs formatting, clippy with `-D warnings`
on three targets (default features, `--no-default-features` and
`x86_64-pc-windows-gnu`), the tests in both feature sets, a `cargo check` of each
optional feature on its own, a compile of the Windows tests (`cargo test --no-run`),
the Python checks, the privacy gate and a check that the tests left nothing in
`TMPDIR`. Run it once before handing work over; while iterating, run the tests you
touched. The steps and commands are in [development.md](development.md).

- **Gating.** Tests of platform-neutral logic are plain `#[cfg(test)]` and build on
  every target; the gate compiles them for Windows and runs none there. A module
  is `#[cfg(all(test, unix))]` only when its subject is a process, a Unix socket, a
  signal or file permissions, or it runs bash fake backends; a single such test in
  a portable module has its own `#[cfg(unix)]`. See
  [Unix gating](development.md#unix-gating).
- **Ignored tests** need a GPU, real `sysfs`, a timing budget or rewrite a
  fixture. They are outside the gate and run on purpose with `-- --ignored`;
  the list is in [development.md](development.md#ignored-tests).
- **`testkit`** (`src/testkit`, test builds only) replaces hand-rolled helpers:
  `TempDir` (removed on drop and on panic), `wait_until` and `PATIENCE` (a ceiling,
  not a delay), `serve_once` for a canned loopback server, `testkit::backend` for a
  fake backend script and a catalog that points at it, `poison` for lock tests.
  The std-only parts are shared with the integration tests in `tests/` through
  `tests/common`. The helper index is the header of `src/testkit/mod.rs`.
- **Seams.** The supervisor runs on a `Host` of three traits (`ProcessHost`,
  `GpuProbe`, `HostClock`), so a test answers GPU reads and process teardown
  without a driver or a process that outlives SIGKILL. `GatewayHost` does the
  same for the gateway.
- **Test inventory.** A change that moves code must neither lose nor add a test:
  `scripts/test-inventory.py save FILE` before and `compare FILE` after.
- **Fixtures.** The golden control-API documents in `tests/fixtures/protocol/`
  pin the wire bytes; after a deliberate change, rewrite them with
  `cargo test --locked regenerate_protocol_goldens -- --ignored` and review the
  diff. The terminal dashboard fixtures come from
  `scripts/generate-tui-fixtures.py`, which the gate runs with `--check`.
- **Gates that read the tree.** `tests/test_architecture.py` holds the module
  layers.
  - `tests/test_docs_drift.py` fails on an undocumented variable, route
    (including the ones `published_field` serves) or command. It fails on a
    catalog, overlay, `app.toml` or `tui.toml` key that
    [configuration.md](configuration.md) does not list or mislabels as required,
    a broken relative link and a top-level module that this file does not name.
  - `tests/test_error_display.py` holds how an error shows its cause.
  - The style rules are held by clippy where a lint exists, by
    `tests/test_style_gate.py` where the rule is a source pattern, and by review
    elsewhere ([style.md](development/style.md)).
  - `tests/test_repository_boundary.py`, `test_path_portability.py` and the
    privacy gate keep the tree free of machine state and personal identifiers.
- **What tests do not show.** Fixtures establish code behaviour. Native model
  compatibility, GPU throughput and desktop rendering need the real hardware and
  are reported separately.

## Decision records

| Record | Decision |
| --- | --- |
| [0001](adr/0001-library-first-single-crate.md) | One crate: a library with thin binaries. |
| [0002](adr/0002-poison-recovering-locks.md) | Locks recover from poison; the std lock methods are forbidden. |
| [0003](adr/0003-typed-errors.md) | Errors are typed enums; the migration is complete. |
| [0004](adr/0004-layered-modules.md) | Modules sit in layers with an architecture test. |
| [0005](adr/0005-desktop-shell.md) | The desktop shell is a workspace member beside the library, with its own gate step. |
| [0006](adr/0006-backend-scopes.md) | Each backend runs in a transient systemd user scope, moved there after the spawn. |
