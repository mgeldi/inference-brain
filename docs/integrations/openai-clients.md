# An OpenAI-compatible chat client

One shape, described end to end: a chat client that talks to a model on this port. It is an
ordinary HTTP client pointed at a base URL with a bearer token, and one name in `model`. The
harness shape — a client that switches models on purpose and fans out over slots — is
[agent-harnesses.md](agent-harnesses.md).

The examples use the starter catalog: `127.0.0.1:8081` (its `[settings].default_port`), the
key `example-gguf`, its alias `default`, and the placeholder token `$INFERENCE_BRAIN_TOKEN`.
Replace them with your own. Every name a client of this port sends is one of the catalog's
own words — a key, an alias, the id a server reports, a role — and this file uses only the
starter catalog's and the placeholder above.

## The shape

```
base URL   http://127.0.0.1:8081/v1        the address of the port, which outlives a model switch
token      Authorization: Bearer …         every peer presents it, this machine's clients included
name       "model": "example-gguf"         a key, an alias, a served id, a role — or absent
answers    status + error.code + Retry-After   the three things a client acts on
```

The port is HTTP/1.1 and plain: no TLS, so no ALPN; no HTTP/2, by negotiation or by the
`PRI` preface; no socket upgrade. A client that offers any of those, or an `https://` base
URL, reaches a port that serves HTTP/1.1 in the clear and nothing else.

## Base URL and token

The address is the launch's public port: `[settings].default_port` when a request names no
port, on the host the row's `--host` states (`127.0.0.1` when it states none). It does not
move when the model changes — that is what the port is for. Read it, with the mode the port
is in, from the control socket — `$XDG_RUNTIME_DIR/inference-brain/control.sock`, the Linux default (`/run/user/<uid>/inference-brain/control.sock` or `/tmp/inference-brain-<uid>/control.sock` where that is not usable; `ib print-env` names the one in use), or
the `$INFERENCE_BRAIN_SOCKET` of a run that moved it:

```bash
curl --unix-socket "$(ib print-env | sed -n 's/^SOCKET=//p')" http://localhost/gateway
```

The clients that ship with Inference Brain (`ib`, the dashboard, the tray app) read the user
id of the process that serves the socket from the connection before they send a byte, and
refuse a socket served by a user who is neither the caller nor root (`refusing to talk to
<path>: it is served by user N ...`). `curl` makes no such check: where another account could
have made the directory, name a socket of your own.

```json
{"listening": true, "address": "127.0.0.1", "port": 8081, "auth": "token", "lan_exposed": false}
```

`auth` is the mode of `[settings].gateway_auth`, and the read **never carries the token**.
The operator prints it once, from the OS keyring, and puts it in the client's configuration:

```bash
ib gateway token          # prints the value to this terminal, and nothing else does
INFERENCE_BRAIN_TOKEN="$(ib gateway token)" && export INFERENCE_BRAIN_TOKEN
```

The `&&` is the point: an empty keyring is an error **exit**, and a plain `export` of the
substitution hands the client an empty value, which is a 401 that names no keyring.

The variable's name is the reader's own: no program in this project reads
`INFERENCE_BRAIN_TOKEN`, and the token is the value a client is configured with, wherever
that lives — a shell, a service unit, a secret store. It is the placeholder this document
writes in place of a real token, and no example here contains a value.

With the token in hand, the request is one POST:

```bash
curl -sS http://127.0.0.1:8081/v1/chat/completions \
  -H "Authorization: Bearer $INFERENCE_BRAIN_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'Host: 127.0.0.1:8081' \
  -d '{"model":"example-gguf","messages":[{"role":"user","content":"Hello"}]}'
```

An OpenAI-compatible SDK is the same client with two configuration values — the base URL
`http://127.0.0.1:8081/v1` and the token as its API key. Pass the token from the
environment, not from a file the client sends; a client that logs its own configuration
prints a secret, and the port's answer never echoes one back.

Three cases are decided on the head, before a byte of the body is read, so an unauthorised
request costs the client a fast answer and the port nothing:

| The head | The answer |
| --- | --- |
| No `Authorization: Bearer <token>`, or a value that is not this port's | 401 `not_authorised`, with `WWW-Authenticate: Bearer` |
| A `Host` naming no address of the port — not the bound host, not `localhost` / `127.0.0.1` / `::1`, not the `host:port` form, not an entry of `[settings].gateway_allowed_hosts` | 403 `host_forbidden` |
| Token mode, and the daemon holds no token because its keyring could not be read | 503 `gateway_token_unavailable`, on **every** request |

The same rules, and the `Origin` rule that rides them, are in
[the token, the Host and the Origin](../control-api.md#the-token-the-host-and-the-origin).
A client that reaches the port through a name the catalog listed in
`gateway_allowed_hosts` sends that name in `Host`; a client that reaches it through a proxy
on the daemon's machine is a peer of the loopback, whatever its own address (see
[the trust boundary](#the-trust-boundary)).

## The name in `model`

The port reads `model` out of a JSON body — a `Content-Type` of `application/json`, a
structured `application/…+json` type, or no `Content-Type` at all and an object after the
blank space — and resolves the name in tiers: the **key** of a row, then its **aliases**,
then the **id its server reports**, then a **role** name of that row. A **served id** that
several rows share is a **family name**: the model that runs answers it, so a client of an
engine family can send one name and get whatever of the family runs.

| What you send | What happens |
| --- | --- |
| The key of the model that is loaded | Forwarded. The body the backend gets carries the id that server reports under the key: key order, blank space and every other value stay as they were. |
| An alias, or the served id, of the loaded model | The same: the name resolves to its key. |
| A served id several rows share (a **family name**) | The model that runs answers it when it shares the id: forwarded, no switch, no mode change. While a stranger runs: the family's preferred member, the row that also aliases the id, when there is one (a switch); else the catalog's default when it shares the id (a switch); else the 404 below. |
| A role name, and its model is the one that runs in the mode the role asks | Forwarded, as a key is. The role's mode is the pair the port serves. |
| Any of them, routable, not the pair this port answers for | **The switch.** Fence, drain, stop, start, then this request is served. Tens of seconds, and every running stream is left to finish. |
| A name this catalog does not have | 404 `model_not_found`, and the answer's `data` is the list of the names a client may send: [the model list](#the-model-list). |
| `model` absent, `null`, or not text | **The missing-model default**: the model this port answers for — the loaded one; while none is, the one the launch gate would wake; while it would wake none, the catalog's `default_model`. The body the backend gets is the body you sent, byte for byte. |
| An empty body, or a body that is not JSON | The same default, and the port reads no name out of it. A multipart upload, a form, plain text: none of them is a refusal, none of them names a model. |
| Two top-level `model` members | 400 `duplicate_model_key`. |
| A JSON body that is not an object, or breaks part-way through | 400 `malformed_json`, and nothing is forwarded. |

A plain key asks for **no mode**: the request is served in the mode the running launch is in,
and nothing restarts for a name that asks nothing. A role is the pair — a model **and** a mode
— and a role whose mode the running launch is not in is a switch of that model into that mode;
a role whose mode the model cannot apply is a 409 `mode_not_applied` that stops nothing. The
whole table, with the splice and the verification rules, is
[the model a request names](../control-api.md#the-model-a-request-names).

The cheapest chat client is the one that sends no `model` at all: it follows the port, and
while a model serves, or the gate would wake one, a client that never names a target asks
for no switch. The request that names none while the port serves and wakes nothing follows
the catalog's default, and a default this port does not answer for **is** the switch. The
most expensive one names a different model in every request; that is a stop and a load per
request, and the dwell, the backoff and the per-minute cap will answer it.

## The model list

`GET /v1/models` is answered by the gateway, in every phase of the launch, from the catalog
the daemon publishes to it. **The backend's own list is never proxied**, so this route names
no file, no directory, no program and no machine path — and it answers while the model is
sleeping, loading, stopped, or leased. It asks for no place in the queue, wakes nothing and
never waits on a lifecycle lock, which makes it the read a client polls.

```bash
curl -sS http://127.0.0.1:8081/v1/models -H "Authorization: Bearer $INFERENCE_BRAIN_TOKEN"
```

Each id is listed **once**: a served id that several catalog entries share (one model in
several contexts behind one name) is one entry, the one that runs or else the one the port
would send the id to, and the other entries stay reachable under their own keys. After the served ids,
each **role** is an entry of its own: the role's name as `id`, with the context, `loaded` and
`engine` of the row the role routes to, so a role of any member of such a family is listed. Each row
carries `id`, `object`, `created`, `owned_by`, `engine`, `loaded`, `model_key`,
`context_window`, `context_length`, `meta`, `aliases`, `roles`, `parallel_slots`,
`slot_context`, `effective_slots`, `slot_policy`, `worker_pool`, `slot_admission` and `vision`. What a
chat client uses from it:

| Key | Use it for |
| --- | --- |
| `id` | The id to send, and the id that server reports the model under. |
| `model_key`, `aliases`, `roles` | Every name this port routes for that model. Send one of them in `model`. |
| `context_window`, `context_length`, `meta.n_ctx` | The context the catalog states, under the three names clients read it by (OpenAI-style `context_length`, llama.cpp-style `meta.n_ctx`): the budget a client plans a prompt against. It is the context the launch is asked for; a `-c` a preset or a mode adds is not reflected. |
| `loaded` | Whether this is the model the daemon runs now. A client that wants to avoid waking a model picks the loaded one; sending any other id loads it. As new as the list's publish: after a switch, read the list again. |
| `engine` | The engine that runs the model: `llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata` or `polystrata`. |
| `vision` | Whether the model's launch reads images: `true`, `false`, or `null` when the engine decides by the model and the port does not know. A client that sends images picks a model with `true`. |
| `created` | The second the daemon **loaded the catalog** these rows come from: the same number in every row of an answer and across requests, moved by a catalog reload — and by the start that loads it — and by nothing else, a switch included. It is not a file time and it names no machine. |
| `owned_by` | Always `inference-brain`, whatever the engine: the port answers for the model, not for an artifact. The engine is `engine`. |
| `slot_admission`, `effective_slots` | How many requests one launch runs at once, and what an `id_slot` you send is worth. For the model that serves these are the facts of the **running launch** — a switch moves them and `created` does not, so the list is the read that follows one. A chat client with one user at a time ignores both; see [slots and `id_slot`](#slots-and-id_slot). |

`loaded` says what the daemon ran when the list was published. A client learns what **answered**
it from that answer's own identity — the port checks a non-streamed answer's `model` against the
route and answers 502 `identity_mismatch` when the two disagree — and from the list, which after
a switch is the newer publish.

A `POST` to `/v1/models` is an inference request like any other, routed and admitted.

The subtree below the list is the port's own as well: `GET /v1/models/{id}` is answered with
**that row** — the object above, not wrapped in a list — for a key, an alias, a served id or a
role name that resolves to it. A family name documents the entry the list shows for it, the
member that runs or else the one the port would send the id to: ask for a key when you plan
against one model. A name the port has no row for is the 404 whose `data` is the list.

Nothing below `/v1/models/` is proxied, whatever the method: `POST /v1/models/{id}` and a longer
path under the list are that 404. `/props`, `/slots` and every other path are the backend's:
while a model runs they reach it, and in a phase where nothing runs the port's 503 names the state
of the launch.

The full semantics and the row's derivation are
[the gateway's own model list](../control-api.md#the-gateways-own-model-list).

## The answers a chat client has to read

Every answer the gateway gives itself is JSON of one shape:

```json
{"error": {"message": "…", "type": "inference_gateway", "code": "model_switching"}}
```

`type` says whose answer it is — a refusal that comes from the backend passes through
untouched, and is not the gateway's to shape. `code` is the word a client acts on; the
sentence is for a person and is not a contract. `Retry-After` is present when time is what
cures the refusal, and absent when asking again cures nothing.

| The `code` | Status | `Retry-After` | What a chat client does |
| --- | --- | --- | --- |
| `model_switching` | 503 | 30 s | The port is switching: the switch did not start in its 60 s bound, **or** the switch's host call ran past its deadline (`[settings].gateway_switch_deadline_secs`, 600 s), which lands this same 503 for the waiters still connected and leaves the fence, the entry and the place with the call. Wait the stated seconds and send again; the streams that held the port are finishing in peace. |
| `gpu_lease_active` | 503 | 30 s | A local process holds the card. The refusal is made **before the body is read**. Wait and send again; the model resumes itself when the last lease ends. |
| `switch_dwell`, `switch_backoff` | 503 | the seconds left | A model that just became ready is not switched away, and a target that just failed is not asked for again. Send the same request again after the stated seconds, or name the model that runs. |
| `switch_rate_limited` | 503 | the seconds to the end of the window | The per-minute cap of routed switches (`[settings].gateway_switch_max_per_minute`, 6 by default) is used up. The request started and fenced nothing. Slow the churn down. |
| `slots_full` | 503 | 1 s | Every slot the ledger numbers runs and its line of 64 is full. A place frees when a stream ends. |
| `body_buffer_full`, `body_share_full` | 503 | 1 s | The bodies the port holds, all of them or that address's share, are all it may — including the **counted** cost of parsing your body. Send less at once. |
| `connections_full`, `peer_connections_full` | 503 | 1 s | The open connections are all the port may hold, or all it gives that address. The connection is closed. |
| `stopped_by_user` | 503 | **none** | An unload is in progress or a conditional unload is holding the model stopped. Report it to the operator. |
| `model_loading_paused` | 503 | **none** | This request needs a load. Wait for the operator to resume model loading. |
| `shutting_down`, `model_unavailable`, `model_not_loaded` | 503 | none, unless the state **is** a lease or a fenced switch, which name 30 s | The daemon is going down, the model failed to start, its backend is gone, or nothing is loaded and no state says why. Report it; a bounded retry is the client's choice. |
| `gateway_token_unavailable` | 503 | **none** | Token mode, and the keyring gave the daemon no token: **every** request of the port answers this. Nothing cures it on the client side. |
| `stale_authority` | 503 | none | The launch your request was admitted under is gone — a queued request of a switch that landed, a slot place of a launch that moved past it. Re-route: send it again, at the model you now mean. |
| `model_not_found` | 404 | none | The name is not in this catalog. The answer's `data` is the list of names that are: read it, pick one, send again. |
| `identity_mismatch` | 502 | none | A routed answer named a model other than the one the port routed it to. Do not trust that body. |
| `mode_not_applied` | 409 | none | A role's mode is not in that model's table. Nothing was stopped; the model that serves keeps serving. The catalog fixes the pair, not the client. |
| `conflict` | 409 | none | The routing host's own refusal, in its words. |
| `lifecycle_owned` | 409 | none | A request for `/load`, `/unload`, `/models/load` or `/models/unload`, and everything under them, in any spelling the backend resolves to them. The model's lifecycle is the control socket's. |
| `slot_mutation_needs_loaded` | 503 | 30 s while a lease is active | A `POST` to a backend slot route (`/slots…`) with no loaded model to change. The slots are the running server's. |
| `not_authorised` | 401 | none | The head carries no token, or not this port's; `WWW-Authenticate: Bearer`. Fix the configuration, not the retry loop. |
| `host_forbidden` | 403 | none | The `Host` (or the `Origin`) names no address of this port. Send the bound host, a loopback name, the `host:port` form, or a name in `gateway_allowed_hosts`. |
| `malformed_json`, `duplicate_model_key`, `invalid_request`, `body_unreadable`, `invalid_conversation_header`, `invalid_target` | 400 | none | The request itself. `malformed_json` is a body the port reads a name out of and cannot: it does not fall back to the loaded model. |
| `body_too_large` | 413 | none | The body is over `[settings].gateway_max_body_mib` (64 MiB by default). A declared length over the limit is refused before a byte is read. |
| `upload_timed_out` | 408 | none | 30 s without a byte of the body, or 300 s for the whole body. |
| `target_too_long`, `headers_too_large` | 414, 431 | none | The head: a target over 65,534 bytes, or more than 100 headers / 417,792 bytes of head. |
| `queue_timeout` | 504 | **none** | The request gave up after 1800 s of waiting for its turn, for readiness, or for a place in the ledger's line. |
| `backend_connect`, `backend_handshake`, `backend_closed`, `backend_request`, `upstream_stopped`, `cancelled_before_dispatch` | 502 | none | The backend behind the port: nothing listening, a connection unusable as HTTP, an answer that ended, a forward that ended. |
| `model_not_served` | 409 | — | The name is a model of the catalog and the port answers for another one. Only a port with `[settings].gateway_routing = "fixed"` answers it, instead of switching: the model that runs stays, and the client names it (or no model) to be served. By default (`route`) such a name **is** the switch; with `loaded` the port serves any name with the model that runs and never answers it. |

One 503 is not like the others. A refusal that **is** a state of the launch keeps the keys
probes read all along and adds the gate's document:

```json
{"error": {"message": "the model is not loaded (stopped)", "type": "inference_gateway", "code": "stopped_by_user"},
 "status": "unavailable", "ready": false, "hibernation": { "state": "stopped", "…": "…" }}
```

The `code` is the word of the reason the refusal carries — a fenced switch answers
`model_switching`, a lease `gpu_lease_active`, a stop `stopped_by_user` — and the phase is
only the fallback for the free text. `Retry-After: 30` rides the two states that end by
themselves, the lease and the switch; a stop and a failed model name no time. The phases and
what each admits are in [Hibernation phase](../architecture.md#hibernation-phase) and
[the inference endpoint](../control-api.md#the-inference-endpoint).

The 503 family a chat client has to tell apart, in one line each:

- a **stop** (`stopped_by_user`, no `Retry-After`) means an unload is in progress or a
  conditional unload is holding the model stopped;
- a **loading pause** (`model_loading_paused`, no `Retry-After`) blocks requests that need a
  load until the operator resumes loading;
- a **lease** (`gpu_lease_active`, 30 s) is the card being borrowed and ends by itself;
- a **switch** (`model_switching`, 30 s) is the port moving to the model you asked for;
- a **dwell, a backoff or the rate limit** (their own seconds) is the port refusing to thrash.

## Streaming

`"stream": true` in a JSON body — a JSON truth, not the string `"true"` — and an answer whose
length is not declared are relayed **frame by frame**: what a backend streams is what the
client reads. The port never parses, verifies, buffers or rewrites a stream, so a streamed
answer carries no identity check; you learn what you are talking to from
[`GET /v1/models`](#the-model-list). A non-streamed answer of a declared length is the
verified path: the port reads it whole (up to four MiB of answer) and checks its `model`
against the route.

What a stream holds, and for how long, is the part clients get wrong:

- **The place on the model is released at the backend's upstream EOF, not when your client
  stops reading.** A client that walks away once the backend has the request gives nothing
  back: only the backend finishing proves that the model stopped computing. The request's
  admission permit rides on past the slot, to the end of the downstream and the host's
  completion of the conversation.
- **A client that stops reading is cut off, the model is not.** 120 s from the moment the
  socket takes no more, measured until the client has read 4 KiB, ends the connection. The
  model is released when the backend has finished.
- **A body that ends in a transport error makes the request's place *uncertain***, which
  blocks an automatic unload until a validated generation request or an explicit launch.
- **A running stream is what a switch drains.** A routed switch never cuts it, and waits for
  it: 60 s, polled every 20 ms. A port that will not drain in that bound answers the requests
  that asked for the switch 503 `model_switching` with `Retry-After: 30`, and lets the streams
  finish.
- **A stream of a sleeping model wakes it.** The request is queued up to 1800 s, so the first
  token of a cold port can be a long time coming: set the client's read timeout to the work,
  not to the model name.

## Slots and `id_slot`

A row's `slot_admission` says what the port does with a request's `id_slot`, and a chat
client's rule is short: **send no `id_slot` and the port is the one who knows**. The whole
rule is [Parallel streams: the slot ledger](../control-api.md#parallel-streams-the-slot-ledger);
the four words and what they mean for a body you send:

| `slot_admission` | Your `id_slot` |
| --- | --- |
| `pinned` — the backend pins slots and the launch **states** two or more | An integer in `0..count` queues you **on that slot**, in order behind whoever holds it; `-1`, `null` or nothing takes the lowest free slot, and the port writes the number into your body. Any other value (a string, a float, a truth, a negative that is not `-1`) is yours, not the ledger's: nothing is written, the body reaches the backend as you wrote it, and the request is counted against a free place. |
| `count` — one slot, a count the engine states for itself, or a backend with no pin declaration | Names the ledger nothing, and **your body is never rewritten**. A number above 0 on a launch of one slot reaches the conversation archive as *your* choice, which is its refusal: the endpoint's activity is recorded as unknown and automatic warm hibernation is blocked until a validated request or an explicit launch. |
| `emulated` — a worker pool of two stated slots or more | Names the gateway's quota of 4 nothing. Not rewritten. A pool shares its context, so one request may hold what another leaves, and the slots are not equal. |
| `unbounded` — the launch states no count at all | The port opens no ledger and names no capacity. Not rewritten. |

The line the ledger keeps is 64 places; a full one is 503 `slots_full` with
`Retry-After: 1`, and the bound is hard: a place that comes free belongs to the head of the
line. The one request the bound never refuses is the one it serves at once. A place in the
line is your request's own, and is given back the moment it goes away — a client that
disconnects, a request that times out, a launch that moved past it (503 `stale_authority`).
On a pinned launch the slot number you are given is one of the sampling options the
conversation identity is built **without**, so pinning a conversation to slot 0 keeps the
identity of the same request with no pin
([Parallel streams and the slot ledger](../hibernation.md#parallel-streams-and-the-slot-ledger)).

## The trust boundary

The port answers whoever can reach its host, which is why it asks every peer for the token,
**the clients on this machine included** (R-8): filesystem locality buys nothing here, and a
loopback port without a token is exactly what a DNS-rebinding page aims at. The rules, in the
words of the reference: [the token, the Host and the Origin](../control-api.md#the-token-the-host-and-the-origin),
[Guarding the public port](../operation.md#guarding-the-public-port-the-token-the-host-and-an-explicit-lan),
[`[settings].gateway_auth`](../configuration.md#settings). What follows is the client's side
of that line.

- **The loopback is the address this port trusts.** `gateway_auth = off` is honoured for a
  loopback bind only, and a non-loopback bind of an open port is **not published**: the load
  is refused naming the key. `GET /gateway` says what is true — `address`,
  `lan_exposed`, the mode, never the value.
- **A proxy on the daemon's machine makes every client loopback.** The peer of a request that
  came through it is `127.0.0.1` (or `::1`, or a mapped `::ffff:127.0.0.1`), so the
  per-address caps of the port are off for its clients and one credential stands for all of
  them.
  - `off` behind such a proxy is a port that demands no token from anyone who can reach the
    proxy.
  - Keep the port bound to the loopback, keep `token`, and put any wider access control in
    front of the proxy, not in it.
- **Per-address accounting is a real limit, and loopback is exempt from it.**
  - 128 MiB of bodies and 32 connections per remote address (a non-loopback IPv6 client is
    keyed as its **/64**, so the temporary addresses of one prefix share one allowance);
  - the clients on this machine are bound only by the 512 MiB and the 256 connections of the
    whole port.
- **The token is one credential, not a per-client identity.** The port has no narrower
  credential to hand out.
  - The gateway strips **its own** token from `Authorization` before forwarding; every other
    value you sent reaches the backend unchanged, so a client that carries a backend's own
    credential sends it as it would to that backend.
  - `x-inference-brain-override` is ignored on the public port, with the token as without it,
    and stripped before forwarding: the door to an override is `ib switch --override` on the
    control socket.
- **No browser page reads this port.** No `Access-Control-*` header is ever sent and no CORS
  preflight is answered: in token mode an `OPTIONS` carries no credentials and is 401. The
  `Origin` of a browser is held to the same name rule as the `Host`, and a second `Host` or
  `Origin` value is refused: 403 `host_forbidden`.
- **The value is a secret in the same class as a cloud key.** It lives in the OS keyring and
  in the memory of the run that read it, is printed once by `ib gateway token`, and reaches no
  event, log, answer, plan, identity, `Debug`, `Display` — and no document, including this
  one. A client keeps it in its own secret store; a chat transcript that pastes it is the
  leak, not the port.

## A cold start, in order

One request for a model this port does not answer for, from a head to an answer, with the
answers a client can meet on the way. The step is the port's own
[the model a request names](../control-api.md#the-model-a-request-names); the cost, from the
operator's side, is [The routed switch on the public inference port](../operation.md#the-routed-switch-on-the-public-inference-port).

1. The head arrives. No token, or a `Host` of nowhere: 401 `not_authorised` or 403
   `host_forbidden`, and the body is never read. A declared length over the body limit: 413,
   the same rule. A GPU lease, a stop: 503 in that state's own words, refused from the head.
2. The body is read whole, charging the body budget its bytes and, before the parse, the
   **counted** cost of the tree the identity is built from. No room: 503
   `body_buffer_full` (or `body_share_full`) with `Retry-After: 1`, and the request is not
   forwarded.
3. The name is resolved. Not in the catalog: 404 `model_not_found` with the list in `data`.
   A JSON body that cannot be read: 400 `malformed_json`. Two `model` members: 400
   `duplicate_model_key`.
4. The name is routable and is not the pair the port answers for, so the switch begins: the
   endpoint is fenced, and the port drains what is running. **Requests queued under the fence
   keep their places and are not cancelled.**
5. The host is asked, once per round of that one attempt, on the quiet fenced endpoint. Every
   concurrent request naming the same target joins the attempt and asks nothing.
6. The bounds answer here. The port will not drain in 60 s: 503 `model_switching` with
   `Retry-After: 30`, the streams finish in peace, the fence is handed back. The switch's
   **host call** outlives its deadline (`[settings].gateway_switch_deadline_secs`, 600 s):
   a call that runs past it records one `gateway_switch_failed` event at Error severity
   (not throttled) and lands 503 `model_switching` with `Retry-After: 30` for the waiters
   that are still connected. The endpoint stays closed until the host returns, and a later
   request for the target is refused at once instead of starting a second call.
   - The model that runs became ready less than the dwell ago and is not idle: 503
     `switch_dwell` with the seconds left.
   - This target failed less than 30 s ago: 503 `switch_backoff`.
   - Six switch attempts started in this minute: 503 `switch_rate_limited`.
   - A role's mode the model cannot apply: 409 `mode_not_applied`, and nothing was stopped.
   - The memory preflight refuses the launch: the control API's 409 naming `ib switch
     --override`, and the model that was serving keeps serving.
7. The named model is stopped out of the way and started. A start that fails and leaves the
   fallback serving is 503 `model_unavailable`, naming the model you asked for and the
   fallback — the port does not answer for the name you sent. The host's own sentence (paths,
   programs, the failed start) goes to the event log as `gateway_switch_failed` and never to
   you; you get "this port could not start MODEL; the daemon's log says why".
8. The request is admitted after the switch: its place in the gate's queue, then its place in
   the ledger's line. A full line: 503 `slots_full`, 1 s. A wait outlasted: 504
   `queue_timeout`, no `Retry-After`. A launch that moved under the wait: 503
   `stale_authority`, which a client answers by re-routing.
9. The routed `model` id is spliced into the body, and on a pinned launch the chosen `id_slot`
   with it — each one copy, paid for in the body budget before a byte of it exists, with the
   `Content-Length` put in step. Nothing else of the body moves.
10. The backend answers. Non-streamed: read whole, its `model` checked against the routed id
    (502 `identity_mismatch` when it names another), then handed to you as the backend wrote
    it. Streamed: relayed frame by frame, never verified. The switch lands, the port records
    `gateway_switched`, and the event log writes one `gateway_slots_admitted` row for the new
    launch — a launch that names no count opens no ledger and writes none.

Tens of seconds is normal for a cold step 7, and a client with a 10-second timeout will show
it as a timeout of its own. Name the model that is loaded, send no `model`, ask the operator
to `ib switch` before the traffic, or set the timeout to the load.

## What a chat client gets wrong

- An `https://` base URL, HTTP/2 prior knowledge, or an upgrade request: this port is
  HTTP/1.1 in the clear.
- A base URL that double-counts the prefix (`…/v1/v1/chat/completions`), or a client that
  reads `GET /v1/models` and expects the backend's ids: the list is the gateway's, in every
  phase, and the ids it names are `id`, `model_key`, `aliases` and `roles`.
- A `Host` no rule knows — a name a proxy forwarded, a name the operator never listed in
  `gateway_allowed_hosts` — which is 403 before the body; and a browser page on another
  origin, which can never read an answer.
- A retry loop over 503s with **no** `Retry-After` — a stop, a failed model, a keyring
  without a token, a 504 — where asking again is the one thing that does not help.
- A retry loop over a per-request model name, which is a per-request switch: the dwell, the
  backoff and the per-minute cap are the port's answer to it, and the card's is the queue.
- A `Content-Type` that is not JSON on a body that names a model: the port reads no name out
  of it, so it goes to the model the port answers for and asks for no switch.
- An `id_slot` on a launch that is not pinned, and a read timeout shorter than a stream.
- A token in a prompt, a transcript, a screenshot, an issue report, a committed file, or a
  client that logs its own configuration.
