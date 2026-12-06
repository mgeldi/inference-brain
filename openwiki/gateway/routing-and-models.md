---
type: subsystem
title: "Gateway routing: names, roles, family ids and the model list"
description: How the public inference port resolves the model a request names (key, alias, served id, role, shared served id as a family name), reads and splices the body without building a tree, verifies the answer, and serves GET /v1/models and /v1/models/{id} from its own allowlisted routing view.
tags: [gateway, routing, roles, model-list, routing-view, allowlist]
sources:
  - id: openwiki-source-1d56747fa12f2635d5bc2fb0
    resource: repo://src/config/gateway.rs
  - id: openwiki-source-894a14c9e129dad4b0d51c68
    resource: repo://src/config/roles.rs
  - id: openwiki-source-006be1a9545446fc62000c7b
    resource: repo://src/inference_gateway.rs
  - id: openwiki-source-7e865391201c1d09c57d48ed
    resource: repo://src/inference_gateway/limits.rs
  - id: openwiki-source-d3b0c0bb2f2b2f345fafa7ef
    resource: repo://src/inference_gateway/model_list.rs
  - id: openwiki-source-eb4e47abac298168e21cfdd4
    resource: repo://src/inference_gateway/routing.rs
  - id: openwiki-source-879d3eaf2d32842c38b3b1db
    resource: repo://src/inference_gateway/routing/decide.rs
  - id: openwiki-source-9faf0c5ebe2f1b4cf6657aae
    resource: repo://src/inference_gateway/routing/scan.rs
  - id: openwiki-source-6f42b29dd86b405824543598
    resource: repo://src/inference_gateway/routing/view_cache.rs
  - id: openwiki-source-75c6595535198c24dce53d6e
    resource: repo://src/protocol/routing.rs
  - id: openwiki-source-77112266d377e9db00771e34
    resource: repo://src/supervisor/failed_load.rs
  - id: openwiki-source-0252274ce609d55442b76584
    resource: repo://src/supervisor/hibernation.rs
  - id: openwiki-source-ea1441856155dd25b57c7014
    resource: repo://src/supervisor/lifecycle.rs
  - id: openwiki-source-ece84a26a1c13f4e5f7ba37c
    resource: repo://src/supervisor/mod.rs
  - id: openwiki-source-435f3af163b3a772d6911a4b
    resource: repo://src/supervisor/recovery.rs
  - id: openwiki-source-bc35cb44dafab7863fd0fd85
    resource: repo://src/supervisor/start.rs
  - id: openwiki-source-ec03e652610d74126b8793f2
    resource: repo://src/supervisor/views.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Gateway routing: names, roles, family ids and the model list

The gateway is a layer-3 module and never imports the supervisor or the catalog's
owner. What the daemon knows of its models reaches the port as one typed value,
the **routing view** (`src/protocol/routing.rs`, L1), and the port keeps the last
one in a leaf cache. Routing (`src/inference_gateway/routing.rs` and its submodules) reads that
cache between the body and the admission: `routing/view_cache.rs` holds the cache,
its publish and its refresh; `routing/scan.rs` reads the request body's own scalars
and whether it carries a picture; `routing/decide.rs` is the decision table, with
`routing/loaded.rs` for the `loaded` word, `routing/vision.rs` for pictures and
`routing/messages.rs` for the messages check; and `routing.rs` keeps the flow of one
routed request (the splice of the served id, the verified answer, admit, the gate's
turn, the slot claim and the host's context preparation). The model list
(`model_list.rs`) answers from the same cache. The request path around these steps is in
[inference gateway](inference-gateway.md), and the switch a routed name can start
is in [switching and slots](switching-and-slots.md).

## The routing view

`RoutingView` describes one state of the daemon: the models a client may name, the
names of each, the slot facts of the launch that runs, and which model is loaded.
`supervisor::views` builds it (`Supervisor::routing_view`) from the published model
list, the catalog's roles and the running plan, and the supervisor **publishes** it
(`publish_routing_view`) when the gateway is configured, when a launch is
installed, when a catalog reload replaces the config (`replace_config`), when
the model that ran stops, exits or is reaped, and when a failed load parks the
model. Every change takes the next version;
the cache never takes a view of a lower version than the one it holds.

The async path reads the cache (`view_cache::read_view`, and `read_list_view` for the
port's own list). A cache of an earlier launch is refreshed on a
blocking thread through `GatewayHost::routing_view`, one refresh at a time, and the
answer is published only if the cache has not moved past the view the refresh read.
The single-flight flag is a guard held by the request that took it, so a client
that resets its connection at the `.await` cannot leave it standing. A gateway the
daemon has never published to has no rows, routes nothing (the body is forwarded
as it came) and answers an empty list; only a read of that never-published state
waits for the first publish, at most 2 seconds.

Each `RoutingModel` carries the catalog key, its aliases, the id its server reports
(`served_model_id`, else the first alias, else the key), the roles that resolve to
it (a name and the mode it asks), the modes its launch can apply and the mode of
the running launch, the context, the launch's slot facts, the pin declaration, the
pool token and the loaded and default markers. The modes and the pool token are
private to the view; a public row never names them.

## How a name is resolved

`RoutingView::resolve` reads the request's `model` in **tiers**, case-sensitively:
the catalog **key**, then an **alias**, then the **served id**, then a **role**
name. Role names are the last tier because a role is a name for a job and a client
that names a model by its key means that model. A key, an alias and a role name
belong to one row: two rows claiming one are refused when the catalog is read
(`IdentityCollision`, `RoleNameCollision`), and a role named like any name of its
own model is refused too (`RoleNamesItsOwnModel`), because the model's own names
would win the lookup and silently drop the role's mode. See
[catalog configuration](../configuration/catalog-and-overlay.md).

The decision table (`routing/decide.rs`: `decide` is pure over the view, the scan and
the model the gate would wake, takes no lock and runs on a blocking thread; its
`Decision` becomes the `Route` the request gets):

| The request's `model` | What the port does |
| --- | --- |
| A key, alias or served id of the model the port answers for | Forward to it. No switch. The body's `model` is spliced to the id the backend serves. A plain key asks for **no mode**: it is served by the mode the running launch is in. |
| A **served id several rows share** (a family name) | If the model that runs or would wake is one of the family: forward, no switch, no mode change. While a stranger runs, it resolves to the family's **preferred member** (the row of the family that also aliases the id, R-M3-59b), else to the catalog's default when the default shares the id, else it is a 404. |
| A name that is routable but is not the **pair** (model, mode) this port answers for | The switch: fence, drain, one host call. The request continues on the new launch. |
| A **role** whose model and mode are what the port answers for | Forward, as a key does. |
| A role whose mode is not the running launch's | The same switch; the **mode rides the switch**, so the host starts the model the role names with that mode's arguments. |
| A role whose mode the model cannot apply | 409 `mode_not_applied`, written by the table itself before anything is fenced; nothing stops. |
| A name the catalog does not have | 404 `model_not_found`, whose `data` is the public list. |
| `model` absent, `null` or not text | The model the port answers for: the loaded one, else the one the gate would wake, else the catalog default. The body is forwarded byte for byte. |
| Two top-level `model` members | 400 `duplicate_model_key`; the port does not guess which the client meant. |
| A JSON body whose top level cannot be read | 400 `malformed_json`; no fallback to the model it has. |
| `messages` an engine would answer with invented text | 400 `invalid_request`, with the sentence that says why. |
| A picture in `messages` or `input` for a model that reads none | 400 `vision_unavailable`, naming the catalog's key; nothing is forwarded and no switch is started. |
| A routable name, with `[settings].gateway_routing = "fixed"` | 409 `model_not_served`; nothing is fenced, stopped or started. |
| Any name, with `[settings].gateway_routing = "loaded"` | The model the port answers for serves it, whatever the name; the body it gets names the id that model serves. |

`[settings].gateway_routing` chooses the table: `route` (the default) is the
table above, `fixed` turns its one answer that moves the endpoint, the switch,
into a refusal, and `loaded` leaves the table aside.

What the port answers for is a **pair**: the model key, and the mode when the name
is a role that asks one. The row's `mode` is the fact the table reads, and the
switch reads the pair the same way at its peek and at the fence. A name of the
client's own that a refusal repeats is cut to 128 characters.

## Reading and splicing the body

The scan (`routing/scan.rs`, `scan`) visits the **top level** of a JSON body once and keeps
only three scalars the gateway owns — `model`, `stream` and `id_slot` — and whether
a picture rides in its `messages` or `input`. Every other member's value is read
past by its bytes, so no tree of the request is built and no table of members or
string per member exists. A body counts as JSON when its
`Content-Type` is `application/json` or an `application/...+json` structured type
with a name before the `+` (parameters cut at the first `;`, case-free), or when
there is no `Content-Type` and the body opens as an object. An empty body, any
other content type (multipart, form, plain text, octet-stream, the bodyless slot
mutations) and a JSON value with non-blank text behind it name no model: they are
forwarded as sent and answered as a request that names none. Only a JSON body that
cannot be read is a 400.

The `model` of the forwarded body is the id the backend serves, spliced into the
bytes the client sent: the scan records the byte span of the top-level `model`
value, and the splice is `body[..start] + the id + body[end..]`, with the
`Content-Length` put in step. The body is never re-serialised. The copy is charged
to the body budget **before a byte is allocated**, through a guard the request owns,
and made on a blocking thread, so an async worker never builds a second body (see
[body budget](auth-and-body-budget.md)).

Behind the routed id the body is the client's: the port **injects no field**
(R-13). A client's `thinking_token_budget` (vLLM's per-request field, which the
launch refuses to fix as a start argument) and its `reasoning_effort` travel to the
backend as written. The one other member the port may write is `id_slot` on a
pinned launch, written by `pinning.rs` ([slot ledger](switching-and-slots.md)).

## The verified answer

An answer of a routed request that did **not** ask for a stream, with a declared
JSON length of at most 4 MiB, is read whole and its `model` is checked against the
routed id (`routing::verified`, `identity_tests`). An answer naming another model is
a 502 `identity_mismatch`, with a `gateway_request_routed` warning naming both ids,
and the backend's bytes reach nobody; an answer naming no model is not
contradicted. A request that asked for a stream, and an answer of no declared
length, are relayed frame by frame and are never verified or rewritten; a client
learns what it is talking to from `GET /v1/models`.

## The port's own model list (`model_list.rs`)

`GET /v1/models` is answered by the gateway in **every** phase of the launch,
loaded included. The backend's own list is never proxied (BC-05). The answer is read
from the routing cache, not from the host: a cache of a launch that is gone is
answered from while the refresh runs behind it, so a lifecycle lock held by a long
start never holds up this route (R-M3-26), which is the call a harness polls while
a model loads. It asks for no queue place, wakes nothing and dials no backend. A
`POST` to the exact list path is an ordinary inference request.

`GET /v1/models/{id}` answers **that row** (the same object one list entry holds),
resolved with the same tiers as a request's `model` (R-M3-30). The document of a
family name is the preferred member's row, else the family's first row, not the
model that runs. Any other request of the subtree, and any name the port has no row
for, is the 404 with the list under `data`; **nothing below `/v1/models/` reaches a
backend**, whatever the method or phase.

A row is **derived** (`PublicModelRow::of`, via `RoutingModel::public`), never
written field by field. Its nineteen keys are the public contract: `id`, `object`
(always `model`), `created` (the second the catalog was loaded, the same in every row
of a publish), `owned_by` (always `inference-brain`), `model_key`, the context as
`context_window`, `context_length` and `meta.n_ctx`, `engine` (the catalog's
`backend_kind` word), `loaded`, `aliases`, `roles`, the four slot facts
`parallel_slots`, `slot_context`, `effective_slots` and `slot_policy`,
`worker_pool`, `slot_admission` and `vision` (`true`, `false`, or `null` when the
engine decides by the model).
`worker_pool` is true only when the catalog's pool token **and** a stated count of
two or more slots both hold; `slot_admission` is `pinned`, `count`, `emulated` or
`unbounded`, derived from the same facts and the backend's `pin` declaration. The
six private keys of a catalog row (`local_path`, `file`, `backend_program`, `hint`,
`performance_history`, `model_ref`) have **no field** to be written into, so no
answer of this port, including the 404, carries a path, a program, a file, a hint,
a history or a remote reference. The catalog's `[roles]` table is published on the
control socket's `GET /models` (`ModelsDto`), not here; a role's mode is no key of a
row.

## Related

- [Inference gateway](inference-gateway.md) and
  [switching and slots](switching-and-slots.md).
- `docs/integrations/` shows a chat client and an agent harness naming models by key
  and by role.
