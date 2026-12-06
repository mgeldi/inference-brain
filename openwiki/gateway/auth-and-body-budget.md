---
type: subsystem
title: "Gateway access control and body budget"
description: Who may ask the public inference port (bearer token, Host and Origin rules, the loopback-only open mode, the token's life in the OS keyring) and how the port bounds the memory a request can make it hold (the body budget, per-address shares and the counted parse cost).
tags: [gateway, authentication, token, host-origin, body-budget, parse-cost, keyring]
sources:
  - id: openwiki-source-ee532a2b9376c7c5550fd8cf
    resource: repo://src/daemon/gateway_token.rs
  - id: openwiki-source-006be1a9545446fc62000c7b
    resource: repo://src/inference_gateway.rs
  - id: openwiki-source-5ea960a1339199dac811d8f2
    resource: repo://src/inference_gateway/auth.rs
  - id: openwiki-source-cb05b9cdda9b8df4b1caa40f
    resource: repo://src/inference_gateway/body.rs
  - id: openwiki-source-3fa3d5abb58859d8f8bac4d1
    resource: repo://src/inference_gateway/budget.rs
  - id: openwiki-source-257e10922c1919c35777d3d7
    resource: repo://src/inference_gateway/budget/parse_cost.rs
  - id: openwiki-source-7082ebcd6c11edcf6f6e6b24
    resource: repo://src/inference_gateway/catalog.rs
  - id: openwiki-source-add2ac2afabd0b1a06b47f0f
    resource: repo://src/inference_gateway/context.rs
  - id: openwiki-source-9c399dd5be3b89912b504543
    resource: repo://src/inference_gateway/error.rs
  - id: openwiki-source-7e865391201c1d09c57d48ed
    resource: repo://src/inference_gateway/limits.rs
  - id: openwiki-source-eb801f84e7653ab2f978196d
    resource: repo://src/inference_gateway/peers.rs
  - id: openwiki-source-acdf39f071e65d9874416045
    resource: repo://src/inference_gateway/reply.rs
  - id: openwiki-source-bd395c49df9cb9a68e87526e
    resource: repo://src/protocol/gateway.rs
  - id: openwiki-source-aac647f79370d45b5574f183
    resource: repo://src/supervisor/gateway_host.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Gateway access control and body budget

The public inference port answers whoever can reach its host, so two things are
decided **before a model is asked for anything**: who may ask, and how much memory
a request may make the gateway hold. Both run in the gateway layer
(`src/inference_gateway/`, L3), are fixed in the build except for a few
`[settings]` keys, and are written down in the "inference endpoint" section of
`docs/control-api.md`. The request path that ties them together is in the
[inference gateway](inference-gateway.md) page.

## The head check (`auth.rs`)

`Auth::check` is the first thing `serve` does with a request: **after the request
head and before the body is read** (BC-11). A peer the port will not serve never
charges the body budget, takes a queue place or dials the backend. An early 401,
403 or token-less 503 carries `Connection: close`, because the body was never
read. The policy (`Auth`) is built once by the daemon and shared by `Arc`; the
token alone can change under it, taken up at once from the keyring through `POST
/gateway/token` (`Auth::replace_token`), and it sits behind an `RwLock` taken for
one statement.

In order, `check` does this:

1. **Token mode.** If the port is in token mode and holds no token, every request
   is answered 503 `gateway_token_unavailable` (see "The token's life" below).
   Otherwise the request must present `Authorization: Bearer <token>`; anything
   else is 401 `not_authorised` with `WWW-Authenticate: Bearer`. The comparison is
   constant time over the whole presented value (the length mismatch folds into
   the same accumulator as the bytes). Every peer presents the token, the clients
   on this machine included (R-8).
2. **Host.** Exactly one `Host` value is required, and it must name an address of
   the port: the bound host, a loopback name (`localhost`, `127.0.0.1`, `::1`),
   the `host:port` form, or an entry of `[settings].gateway_allowed_hosts`. Names
   are matched case-free and trimmed the way the header is cut; after a bracketed
   IPv6 only a port may follow. Anything else is 403 `host_forbidden`. This is the
   DNS-rebinding rule, stated against an HTTP/1.1-only gate where the header is
   the whole of what the client claims to be addressed as.
3. **Origin.** At most one `Origin`. A present `Origin` is held to the same name
   rule (R-M3-39); a request with none is not refused for that. The port answers
   no CORS preflight and never sends an `Access-Control-*` header, so a browser
   page cannot read an answer. In token mode a preflight, which carries no
   credentials, is answered 401 first.

`[settings].gateway_auth` is `token` (the default) or `off`. `off` drops the
token and **nothing else**: the Host and Origin rules still hold in both modes
(R-M3-45). Because an open port is only safe on the loopback, `Auth::can_publish`
lets a non-loopback bind through only in token mode; `GatewayPorts::publishable`
asks it for every path — the bind of `ensure_host`, the hand-over of `serve_on`
and the bind itself — and a refused bind is `ListenError::NotPublished` naming the
key (D-003: LAN exposure is explicit). Behind a local reverse proxy every client
looks like `127.0.0.1`, so `off` there demands no token from anyone who reaches
the proxy and `token` is one credential shared by the proxy's clients; the docs
say to keep the port on the loopback in token mode and put wider access control in
front of the proxy.

**What is forwarded.** The gateway strips **its own** bearer value from
`Authorization` before forwarding (`strip_own_token`): the backend is not the
port's client. Every other `Authorization` value and every other header the client
sent reaches the backend unchanged. `x-inference-brain-override` is ignored on the
public port, with the token as without it (R-M3-37); the preflight override's only
door is `ib switch --override` on the control socket, and the header is stripped
from the forwarded request.

Refusals reach the event log as `gateway_auth_rejected` and `gateway_host_forbidden`
through the throttled `Notices` (each kind at most once a minute), and neither the
presented value nor the refused name is echoed in the answer.

## The token's life (`daemon/gateway_token.rs`)

The token is the one secret the product generates for itself. It is a
`GatewayToken` of 32 OS random bytes written as 64 lowercase hex digits, stored in
the OS keyring under the credential name `gateway-token` (`TOKEN_CREDENTIAL`).
`gateway_token::prepare(mode, allowed_hosts, events)` is the daemon's whole
handling of it, called from `configure_gateway` **after** the catalog read has
released the lifecycle lock (the keyring is never touched under that lock). It
distinguishes three facts of the keyring:

| Keyring answer | Result |
| --- | --- |
| The credential exists | It is read and used, so a restart keeps the value clients were given. |
| "No such item" (`CredentialError::Missing`: on Linux `secret-tool lookup` exit 1 with nothing on either stream; on Windows `CredReadW` failing with `ERROR_NOT_FOUND`) | A genuine first start: one token is generated, stored and used, and an Info event says so. |
| Anything else (locked, unreachable, empty, a tool that failed, and on Windows every `CredReadW` failure that is not `ERROR_NOT_FOUND`, or a credential with no value or no text) | **No token is generated and none is kept**; the port is built in token mode with no token (`Auth::unavailable`), and one Error event of kind `gateway_token_keyring` says why. |

A store that fails after a genuine miss is the same unusable case: the generated
value is dropped, not kept in memory. An unreadable token is not a secret, it is a
door nobody can open, and a daemon that drew a fresh token on a read error would
overwrite the value its clients were configured with (R-M3-48). So the port stays
bound, `GET /gateway` still says `auth: token`, and **every request is answered 503
`gateway_token_unavailable`** with fixed words naming the keyring and the remedy,
no `Retry-After` and no token text. The operator's ways out are to make the keyring
readable and restart, or to set `gateway_auth = "off"` for a loopback bind. On
Windows the credential must be written through the product: an entry typed into
Credential Manager is UTF-16 and the daemon reads UTF-8.

With `gateway_auth = "off"`, `prepare` builds an `Auth` with no token
(`Auth::open_allowing`) and the keyring is not read at all.

`ib gateway token` is the one sanctioned door through which the value reaches a
person: it reads the keyring and prints to the operator's terminal (see
[CLI](../frontends/cli-tui-app-gui.md)). The value is in no event, log line, answer,
plan, identity, `Debug`, `Display` or `GET /gateway` document; `GatewayToken`'s
`Debug` prints `[redacted]`.

## `GET /gateway` (`catalog.rs`, `protocol/gateway.rs`)

`GatewayPorts::dto` answers the local read from the gateway's own state for one
statement and asks no DNS: `listening`, the bound `address`, the `port` (the port
of the model that runs, or the catalog's default, when it listens; else the lowest
one), the `auth` word (`token` or `off`) and `lan_exposed`
(any listener whose bind is not a loopback). The idle value, for a daemon that has
bound no public port, is `listening: false` with `auth: token`, the mode the port
is built in. `GatewayCatalog` is how the daemon hands the gateway its config: the
four numbers (`max_body_mib`, `switch_dwell_secs`, `switch_max_per_minute`,
`switch_deadline_secs`) and the prepared `Auth`; the gateway reads no config
module (the seam).

## Reading the body (`body.rs`)

A request is read **whole before it is admitted**, so a slow or stalled client
holds a capped connection and never a place in the admission queue. The size limit
(64 MiB, or `[settings].gateway_max_body_mib`) is checked twice: on the declared
`Content-Length` before a byte is read (`refuse_declared`, 413), and on the bytes
as they arrive, which is all there is for a chunked body. The read has a 30 s
idle timeout and a 300 s total (both 408 `upload_timed_out`). A client that goes
away mid-upload is `ClientDisconnected`, gets no reply, and is logged as
`gateway_client_disconnected` (throttled).

## The body budget (`budget.rs`)

The size limit of one body does not bound the memory of many connections, so
`BodyBudget` bounds all bodies held at once. A body **reserves its bytes before
the first is read** (its declared length, or as it grows if chunked) and keeps
them while it is queued and until it is sent to the backend or the request is
answered or abandoned. The reservation is an RAII `Reservation`; nothing waits for
the budget (it is not a queue). The caps are:

| Cap | Value | Refusal |
| --- | --- | --- |
| All bodies held, over all connections | 512 MiB | 503 `body_buffer_full`, `Retry-After: 1`, body not read |
| Held by one remote address | 128 MiB (a quarter) | 503 `body_share_full`, `Retry-After: 1` |
| Open connections, all | 256 | 503 `connections_full`, connection closed |
| Open connections of one remote address | 32 | 503 `peer_connections_full` |

Which cap applies to a peer is read off its **own canonical address** first
(`::1` and an IPv4-mapped `::ffff:127.0.0.1` are this machine, R-M3-47): the
clients on this machine have no share of the bodies and no per-address connection
cap, only the whole 512 MiB and 256 connections bound them. Who shares a cap is
the key in `peers.rs`: an IPv4 address is itself and a **non-loopback IPv6**
address is its **/64** (BC-12), so a host rotating temporary addresses buys no new
allowance. `PeerCounts` holds the connection counts; its places are released on
drop.

A splice the route makes (the routed `model`, the slot number) is a second copy of
the body. It is charged to the same reservation **before a byte of it is
allocated**, through a guard taken on the async side that travels into the blocking
step that makes the copy, so a client that resets its connection gives the charge
back. A request whose two bodies the budget cannot hold is refused with no second
body ever existing. See [routing](routing-and-models.md).

## The counted parse cost (`budget/parse_cost.rs`, `context.rs`)

A body is not the whole of what a request costs. When the host prepares a
conversation (hibernation on, a backend whose context is prepared, the archive
open), it parses the body into a tree, writes the canonically sorted text the
identity is hashed from and keeps a digest chain. That peak is **counted, not
estimated** (BC-13), because a fixed multiple of the body's length is no bound:
`{"messages":[0,0,...]}` puts a whole node behind two bytes of text.

- **The count.** One pass over the body, a serde visitor that builds no tree and
  counts values, array elements, object members, numbers, key and string bytes and
  nesting, yields `Counted`. Constants named for what they pay for (each
  `size_of` of the real type it stands for plus the allocation slack of its
  container) turn the shape into bytes. A repeated object key is charged for
  **every** occurrence, and a number by an upper bound of its canonical text, not
  by the bytes of its input (R-M3-55). The count is never below what the parse
  builds; the allocation-counting test allocator (`testkit::alloc`) measures that
  claim. A body that is not one JSON document (text behind the value included) is
  refused by the count and answered as a body the archive cannot parse: no room
  is asked and no parse runs (C-N1).
- **The charge.** The counted peak is charged to the reservation of the body it is
  built from (`Reservation::allowance`, `Allowance::room`) **on top of** the body's
  bytes, against the same cap and the same address share, so a client cannot buy a
  second allowance with the first. It is split into a `ParseRoom` of three parts,
  each a `ParseCharge` guard given back at the end of what it pays for: the
  **tree** part (returned the moment the parse returns, via `charged`), the
  **completion** part (rides the request's `ContextPrepared` until the response
  has drained) and the **archive** part (rides the archive's live context until it
  is replaced, retired or discarded).
- **Where it is asked.** `ContextRequest` carries the reservation's handle across
  the `GatewayHost` seam. The host counts the body before it takes the lifecycle
  lock and asks for the room **only where it will build a tree at all** (R-M3-54):
  a request the archive does not serve (the policy is off by default, or the
  backend prepares no context) is charged as its body and nothing more.
- **No room is a refusal, not a skip.** For a tree that is to be built and has no
  room, the request is answered the 503 of a full budget (`body_buffer_full` or
  `body_share_full`) with `Retry-After: 1`, is **not forwarded**, builds no tree,
  and the endpoint's activity is not declared unknown (R-M3-53); the budget's own
  event (`gateway_body_budget_full`, throttled) is the record. See
  [hibernation and caches](../caches/hibernation-and-caches.md).

## Related

- [Inference gateway](inference-gateway.md): the whole request path and limits.
- [Credentials and process safety](../security/credentials-and-process-safety.md):
  how the keyring is read and written.
- [Catalog and overlay configuration](../configuration/catalog-and-overlay.md):
  the `[settings]` keys.
