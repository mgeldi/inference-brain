# An agent harness

The second shape: a harness that runs jobs. It picks a model per task, fans work out over
several parallel streams, streams them, and survives a model change in the middle. It is a
**plain client of the public inference port** — the base URL, the token and the `model` name
are the whole of what it touches. The chat-client shape is
[openai-clients.md](openai-clients.md); this file is what changes when a client becomes an
agent, and it uses the same placeholders: `127.0.0.1:8081`, `$INFERENCE_BRAIN_TOKEN`, the
starter key `example-gguf`, and role names a reader invents (`coder`, `fast`, `long`).

Every name in this file is a generic one: the starter catalog's key and alias, the
placeholder token, and role names a reader invents. A harness with its own model-selection
plugin — its own idea of a role, its own routing table, its own retry policy — docks on
this port as a plain client: the port knows a bearer token and a name in `model`, and
nothing about who chose it. The plugin lives above the client and changes none of the
rules below.

## The loop

```
1  read     GET /v1/models once per plan: the names, the roles, the slot facts, the context
2  choose   a role name for a job, a key for one model, or no model at all to follow the port
3  send     POST /v1/chat/completions with "stream": true, and one bearer token
4  read     the status, the error's code, and a Retry-After when there is one
5  act      re-send, re-route, fan out, or stop and tell a human — the code decides which
6  account  a switch costs tens of seconds: spend it on purpose, not per turn
```

## Start-up

The operator hands the harness two values, and nothing else: the read of the control
socket — `$XDG_RUNTIME_DIR/inference-brain/control.sock`, the Linux default (`/run/user/<uid>/inference-brain/control.sock` or `/tmp/inference-brain-<uid>/control.sock` where that is not usable; `ib print-env` names the one in use), or the
`$INFERENCE_BRAIN_SOCKET` of a run that moved it — and the token from the OS keyring:

```bash
curl --unix-socket "$(ib print-env | sed -n 's/^SOCKET=//p')" http://localhost/gateway
ib gateway token
```

The clients that ship with Inference Brain (`ib`, the dashboard, the tray app) read the user
id of the process that serves the socket from the connection before they send a byte, and
refuse a socket served by a user who is neither the caller nor root (`refusing to talk to
<path>: it is served by user N ...`). `curl` makes no such check: where another account could
have made the directory, name a socket of your own.

The read answers `listening`, `address`, `port`, `auth` and `lan_exposed` — the base URL and
the mode of the port — and never the token.

`ib gateway token` prints the value to the operator's terminal, from the OS keyring; the
harness keeps it in its own secret store, sends it as `Authorization: Bearer <token>`, and
writes it into no prompt, log, trace, metric, transcript, fixture, report or commit.

A harness that logs its configuration logs a secret: log the base URL, the mode and the model
names, and the token's absence or presence.

Then read the list, which is the gateway's own and answers in every phase of the launch —
sleeping, loading, stopped, leased — without waking anything, without a place in the queue
and without a lifecycle lock
([the gateway's own model list](../control-api.md#the-gateways-own-model-list)):

```bash
curl -sS http://127.0.0.1:8081/v1/models -H "Authorization: Bearer $INFERENCE_BRAIN_TOKEN"
```

What a harness builds from the keys of a row (one row for each served id, then one for each
role name). A shared id is the entry of the member that runs, or else of the member the port
would send it to, and a role name is an entry with the facts of the row the role routes to:

| The key | The harness's use |
| --- | --- |
| `roles` | The names of **jobs**. A harness routes by these, and the mode the role states rides the switch (R-7). A role is a pair: a model and a mode of it. |
| `model_key`, `aliases`, `id` | The names of **models**, for a request that means one model and asks no mode. |
| `context_window`, `context_length`, `meta.n_ctx` | The prompt budget to plan a fan-out and a truncation against, under the three names clients read it by. |
| `loaded`, `engine` | Whether the daemon runs this model now (a harness that wants no wake picks the loaded one), and the engine that runs it: `llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata` or `polystrata`. |
| `effective_slots`, `parallel_slots`, `slot_context`, `slot_policy` | How many streams one launch runs at once, and what each of them gets: `split_evenly`, `shared_pool` or `replicated`, `null` when the engine does not divide its context. For the model that serves, the first and the last are facts of the **launch that runs**, so a switch moves them. |
| `slot_admission` | `pinned`, `count`, `emulated` or `unbounded`: what a harness's `id_slot` is worth, if anything. The word is the launch's, and for the model that serves the capacity behind it is that launch's number (`effective_slots`), except on a pinned launch, where it is the count the row states. See [the fan-out](#the-fan-out-slots-and-id_slot). |
| `worker_pool` | The pool flag, derived from the catalog's pool token **and** a stated count of two slots or more. A pool shares context, so its slots are not equal, and the gateway's quota of 4 stands in for them. |
| `created` | The second the daemon **loaded the catalog** these rows come from: one number across requests, moved by a catalog reload — and by the start that loads it — and by nothing else. A harness that caches the list invalidates on `created`, not on a timer, and re-reads after every switch, which moves the slot facts and leaves this number where it was. |
| `owned_by`, `object` | Constants: `inference-brain` (for every engine; the engine is `engine`) and `model`. A row is derived from the catalog, and no key of it names a file, a path, a program, a hint, a history or a remote reference (R-2). |

`loaded` is the state of the daemon at the list's publish, and after a switch the list is the
newer publish. A harness learns what **answered** a request from that answer's identity, which
the port verifies against the route. `GET /health` while nothing
is loaded answers 200 with `loaded: false`, `ready: false` and `can_wake`, from the gate —
the cheap poll of a cold port; while a model runs the backend answers it.

## Naming: roles, keys, and the default

A name is resolved in tiers — the key, an alias, the id the server reports, then a role name
of that row — and a key, an alias and a role name two rows claim is refused when the catalog
is read, so a harness never has to guess which tier it hit. A **served id several rows share**
is the one shared name, a **family name**: the port answers it with the model of the
family that runs, with no switch and no mode change, so a harness that names the family rides
the model that runs.
([the model a request names](../control-api.md#the-model-a-request-names)).

- **A role is the harness's word.** `{"model": "coder"}` is a job: the port routes to that
  role's model and, when the running launch is not in the role's mode, **switches it into
  that mode**.
  - The pair rides the fence, the drain and the dwell like any other switch, and the model's
    backoff window is the same one a mode change arms (keyed by endpoint and model).
  - The next request of the same role is served by that launch and relaunches nothing.
  - A mode the model cannot apply is 409 `mode_not_applied`, and nothing is stopped for it.
- **A key asks for no mode.** `{"model": "example-gguf"}` is served in the mode the launch
  that runs is in, including a mode some role gave it earlier. A harness that wants a mode
  asks for a role: a model-and-mode pair comes from `[roles]` and from nowhere else in a
  request.
- **No `model` at all is the follow-the-port shape**, and it is the right one for a harness
  that runs one model at a time.
  - The request goes to the model this port answers for — the loaded one, else the one the
    gate would wake, else the catalog's `default_model`.
  - The body reaches the backend byte for byte, and no switch is asked for **while the port
    answers for a model**, loaded or wakeable: with neither, the request carries the
    catalog's default, and a default the port does not answer for is the switch.
- **A 404 is the port telling the harness its table is stale.** `model_not_found` carries the
  whole public list in `data`: re-read, re-pick, send again. A name the harness invented is
  never answered by the loaded model, and a JSON body the port cannot read is
  `malformed_json`, not a fallback.
- **The pair the harness sends is the identity of the endpoint.** Two roles naming two modes
  of one model alternate a stop and a load on one port, exactly as two models do: the
  harness's own model-selection plugin has to know that a mode change **is** a switch.

## The switch budget

One model per public port, so a switch is a lifecycle mutation of the endpoint: a stop and a
load of tens of seconds, paid for by every client of that port. The port bounds it from
several sides, and a harness plans against each:

| The bound | Default | The answer when it is passed |
| --- | --- | --- |
| Drain of the fenced endpoint | 60 s, polled every 20 ms | 503 `model_switching`, `Retry-After: 30`. The streams that hold the port finish in peace and are never cut. |
| The switch's **host call** | 600 s, `[settings].gateway_switch_deadline_secs` (`0` is refused at the load) | 503 `model_switching`, `Retry-After: 30`. A call that runs past it records one `gateway_switch_failed` event at Error severity (not throttled), and that 503 lands for the waiters that are still connected; the endpoint stays closed until the host returns, and a later request for the target is refused at once instead of starting a second call. |
| Dwell over a freshly ready model | 30 s, `[settings].gateway_switch_dwell_secs` (`0` is no dwell) | 503 `switch_dwell` with a `Retry-After` of the seconds left. The dwell reads the pair, so a mode change of the model that runs is held by it too. |
| Backoff after a switch that failed | 30 s, per endpoint and model | 503 `switch_backoff`, the seconds left. |
| Switch attempts one gateway may **start** in a minute | 6, `[settings].gateway_switch_max_per_minute` (`0` is no limit) | 503 `switch_rate_limited`, the whole seconds until the oldest place leaves the window. The request started and fenced nothing. |
| A request's wait for its turn, and for a place in the ledger's line | 1800 s each | 504 `queue_timeout`, no `Retry-After`. |

What that means for a plan:

- **Group work by model.** Five tool calls that want the coding model are one switch and five
  streams; five turns that alternate two roles are up to five switches, and the cap of six
  started attempts a minute answers the **seventh**.
- **Pre-warm on purpose.** The first request naming a target pays the load. A harness that
  knows its next phase sends one small request for it, and lets the dwell settle; the operator
  can do the same from the control socket, which is the door a harness does not have.
- **Do not retry a switch in a tight loop.** `switch_dwell`, `switch_backoff` and
  `switch_rate_limited` each name the seconds to wait, and a refusal, the dwell and the
  backoff cost no quota: a retry that ignores the words is refused again for nothing and
  wastes only the round trip.
- **Re-route on `stale_authority`.** A request queued under a fence that a launch landed
  through is answered this way: the model it was routed to is gone. Send it again at the
  target it now means, do not replay the plan.
- **A refusal of a switch leaves the server alone.** The preflight's 409, the dwell, the rate
  limit and `mode_not_applied` all stop nothing: the model that serves keeps serving, so a
  harness may safely finish its work on it.

## The fan-out: slots and `id_slot`

The row states the capacity, and a harness opens at most that many streams at one port:

- the slots a launch **states** for a pinned launch;
- its `effective_slots` for a launch the engine places itself (a llama.cpp row with no `-np`
  runs four it never stated);
- the gateway's quota of **4** for a worker pool;
- no limit where the launch names no count — all capped by the 256 connections the port may
  hold.

Above the capacity stands a line of 64 waiting places:

- Full line, every place running: 503 `slots_full` with `Retry-After: 1`. A place frees when
  a stream ends, and when a queued request's client goes away. The bound is **hard**: a place
  that comes free behind a full line belongs to its head, never to the newcomer.
- The one request the bound never refuses is the one served **at once**: a free place with
  nobody ahead of it.
- A place in the line is the request's own, and is given back the moment the request is
  dropped — a client that disconnects, a future cut short, a wait that timed out. A harness
  that abandons a queued request costs nobody its place.

`slot_admission` decides what a harness's `id_slot` is worth, and the rule is one sentence:
**send `id_slot` only to a `pinned` row.**

On `count`, `emulated` and `unbounded` launches the port never rewrites a body and the number
names the ledger nothing. And a client's own `id_slot` above 0 on a launch of one slot is the
conversation archive's refusal, which records the endpoint's activity as **unknown** and
blocks automatic warm hibernation until a validated request or an explicit launch
([Parallel streams and the slot ledger](../hibernation.md#parallel-streams-and-the-slot-ledger)).

On a `pinned` launch, whose row states two slots or more:

| You send | The ledger |
| --- | --- |
| an integer in `0..count` | You queue **on that slot**, in order, behind whoever holds it — and a request pinned to a busy slot holds the line, with other slots standing idle. |
| `-1`, `null`, nothing | The lowest free slot, and the port writes the number into your body. The choice is the gateway's: a launch that would have picked its own slot by prefix similarity is told which one to take, so a multi-turn client of a pinned launch loses that reuse. |
| anything else — a string, a float, a truth, `-2` | Not a word for "you choose". Nothing is written, the body reaches the backend as you wrote it, and the engine answers a name it does not serve in its own words. Counted against a free place all the same. |

For a multi-turn harness the rest is the names it sends: `X-Inference-Brain-Conversation-ID`
is the harness's own id for a conversation, and a value that is not text is 400
`invalid_conversation_header`. The slot number is one of the sampling options the conversation
identity is built **without**, so a request pinned to slot 0 keeps the identity of the same
request with no pin.

A **worker pool** (`worker_pool: true`) is a launch of unequal slots: it shares its context,
is admitted by the gateway's quota, and has no slot-save path, no snapshot when it is switched
away, no switch cache and no prompt cache ([Worker pools](../configuration.md#worker-pools),
[What can be saved](../hibernation.md#what-can-be-saved)).

## Streaming, and the lease over the stream

A streamed answer (`"stream": true`, a JSON truth) is relayed frame by frame: the port never
parses, verifies, buffers or rewrites it, and a harness learns what it is talking to from
[`GET /v1/models`](../control-api.md#the-gateways-own-model-list), not from the stream. The
request's place on the model, and the lease that place rides on, outlive the client:

- **The slot is released at the backend's upstream EOF.** A harness that stops reading, times
  out, cancels the task, or closes the connection once the backend has the request gives
  nothing back: only the backend finishing proves the model stopped computing. A stream you
  abandon is a slot you still occupy, until the model is done with it.
- **The admission permit rides past the slot**, to the end of the downstream and the host's
  completion of the conversation, so the gate's serial rule covers the gap: a manual unload,
  a routed switch and the accounting of the card see every request the ledger is holding.
- **A client that will not read is cut off; the model is not.** 120 s from the moment the
  socket takes no more, measured until the client has read 4 KiB, ends the connection.
- **A response that ends in a transport error at the backend makes the place
  *uncertain***, which blocks an automatic unload until a validated generation request
  or an explicit launch. The harness's own going away is no such error: a client that
  dies mid-stream keeps the place it holds and marks nothing.
- **A switch drains a running stream; a lease does not.** The fence never cuts a stream and
  waits for it: 60 s of drain, polled every 20 ms, and a port that will not drain inside the
  bound answers 503 `model_switching` with `Retry-After: 30` and lets the streams finish.
  - A GPU lease takes the card: the first lease blocks the gate and **stops the model**, so a
    stream running at that moment ends mid-body, and that is all the lease does to the
    request: the step advances the launch's epoch, and a permit of a launch that is gone
    writes no *uncertain* mark ([GPU leases](../operation.md#gpu-leases)).
  - While a lease owns the card every inference request is 503 `gpu_lease_active` with
    `Retry-After: 30`, refused before its body is read, and the model resumes after the last
    lease ends, when the card has settled.
  - A harness that streams long turns is a harness whose work a lease cuts short.

## The answers a harness acts on

The full table of `code` words, their status and their `Retry-After` is
[The answers a chat client has to read](openai-clients.md#the-answers-a-chat-client-has-to-read).
Grouped by the action a harness takes:

| The action | The codes |
| --- | --- |
| **Re-send after `Retry-After`.** Time cures it. | `model_switching` (30 s), `gpu_lease_active` (30 s), `switch_dwell` / `switch_backoff` / `switch_rate_limited` (their own seconds), `slots_full` / `body_buffer_full` / `body_share_full` / `connections_full` / `peer_connections_full` (1 s). |
| **Re-route.** Your view of the endpoint is behind the lifecycle. | `stale_authority` (the launch you were admitted to is gone), `model_not_found` (404: the list is in `data`), `identity_mismatch` (502: the answer named another model). |
| **Stop, and tell a human.** | `stopped_by_user` (an unload is in progress or a conditional unload is holding the model stopped), `model_loading_paused` (the request needs a load and loading is paused), `gateway_token_unavailable` (every request of the port, until the keyring works), `shutting_down`, `model_unavailable`, `model_not_loaded`, `queue_timeout` (504). |
| **Fix the catalog, not the client.** | `mode_not_applied` (409), `conflict` (409), the preflight's 409 naming `ib switch --override`. |
| **Fix the request.** | `malformed_json`, `duplicate_model_key`, `body_too_large`, `upload_timed_out`, `body_unreadable`, `invalid_request`, `target_too_long`, `headers_too_large`, `invalid_conversation_header`, `not_authorised`, `host_forbidden`, `lifecycle_owned`. |
| **The backend's own words.** | A refusal from the backend passes through untouched; `type` of `inference_gateway` is how you tell the port's answers from the engine's. A backend that closes before answering is 502 `backend_closed`. |

The 503 that **is** a state of the launch carries, beside the `error`, the keys a probe
already reads — `status: "unavailable"`, `ready: false` and the `hibernation` document whose
`state` is the phase the gate is in. A GPU lease (`gpu_lease_active`) ends by itself.
Loading resumes after the operator clears a loading pause (`model_loading_paused`).
The phases and their admission are
[Hibernation phase](../architecture.md#hibernation-phase).

## The boundaries a harness keeps

The trust boundary is the port's, stated whole in
[the token, the Host and the Origin](../control-api.md#the-token-the-host-and-the-origin);
what it costs a harness is concrete:

- **One credential, no per-client identity.** In `token` mode every peer presents the same
  token, this machine's clients included (R-8), and the port has no narrower credential to
  hand out: it cannot tell one harness from another, cannot bill, throttle or trust by
  client, and `x-inference-brain-override` is ignored on the public port with the token as
  without it. A harness that needs its own identities puts them **above** the port — its
  own users, its own keys to its own clients — and treats this token as one shared
  machine secret.
- **The loopback is the address the port trusts, and a proxy dissolves it.** A reverse proxy
  on the daemon's machine puts every client of the world behind `127.0.0.1`.
  - The per-address body share (128 MiB) and connection cap (32) stop applying per client,
    and `gateway_auth = off` behind such a proxy is a port that demands no token from anyone
    who can reach the proxy.
  - Keep the port on the loopback in `token` mode; put access control in front of a proxy,
    not in it.
  - A non-loopback bind **with** a token is published, and `GET /gateway` says so in
    `lan_exposed` and `address`: a harness that reads `lan_exposed: true` knows its base URL
    is reachable beyond the machine, and protects the token accordingly.
- **The body is bounded, counted.** `[settings].gateway_max_body_mib` (64 MiB) per body,
  512 MiB of bodies held at once by the port and 128 MiB by one remote address, and the
  parse of a JSON body is **counted** from its shape and charged on top of its bytes.
  - Where the daemon prepares conversation contexts, that is with hibernation on and a
    backend whose context is prepared. There the rule is the budget's: a counted peak that
    does not fit is 503 `body_buffer_full` with `Retry-After: 1` — for a client on this
    machine, the 512 MiB of the whole port, since the loopback has no share of its own —
    forwarded to no backend, parsed not at all, and asked to be tried again.
  - With hibernation off, which is the default, a request is forwarded as the body it is,
    and no tree is charged for it.
  - Plan prompts against `context_window`, and split work across streams rather than into
    one enormous body.
- **No browser surface.** No `Access-Control-*` header is ever sent and no preflight is
  answered: a harness that fronts a web page terminates the token on its own side and never
  puts it in a page.
- **The lifecycle is not yours.** `/load`, `/unload`, `/models/load`, `/models/unload` and
  everything under them — in any spelling a backend resolves to them — are 409
  `lifecycle_owned`, answered before the request is read. Starting, stopping, switching,
  overriding the memory preflight, leasing the GPU and reloading the catalog all belong to
  the control socket, whose boundary is filesystem access to a private socket
  (directory 0700, socket 0600). A harness that wants those owns a different program, and
  the operator's `ib`, the tray app and the desktop app are already that program.
- **The token never comes back from the port.** No answer, event, log, `Debug`, `Display`,
  plan, identity or document carries it; `GET /gateway` names the mode, not the value. A
  harness that echoes request headers into a trace echoes the secret, so strip
  `Authorization` at the edge of its own logging, and keep the value out of prompts: the
  model's context is a transcript a user may read.

## A worked sequence

One port, two roles, and a plan that wants both. The answers are the interesting part.

The catalog of the example is the starter one, with a `runtime_mode_profile` on the row — a
llama.cpp row whose modes are applied by restarting, which is what makes a mode a legal ask
of it.

The row's arguments state `-np 4` (a stated count of two slots or more is what makes a
launch `pinned`), and two roles are added in the shape
`coder = { model = "example-gguf", mode = "thinking" }` and
`fast = { model = "example-gguf", mode = "fast" }` under `[roles]`
([`[roles.<name>]`](../configuration.md#rolesname)).

| Step | The port |
| --- | --- |
| The harness starts. `GET /v1/models` answers one row: `roles: ["coder","fast"]`, `slot_admission: "pinned"`, `parallel_slots: 4`, `effective_slots: 4`, and the port answers for `example-gguf` in `thinking`. | The list is the gateway's own, and it answered in this phase whatever the launch was doing. |
| Three streams, `"model": "coder"`, `"stream": true`, no `id_slot`. | The pair is what runs: no switch. Each request takes a slot, and the port writes its number into each body. |
| Two more streams, `"model": "fast"`. | A mode change of the model that runs **is** a switch away from it: 503 `switch_dwell` with the seconds left, because that launch became ready 8 s ago and is not idle. The three running streams are untouched. |
| The harness waits the stated seconds and re-sends. | The endpoint is fenced, the three `coder` streams drain, the model is stopped and started in `fast`, and the two requests are admitted after it: tens of seconds of cold start, `gateway_switched` in the event log, one new `gateway_slots_admitted` row naming the capacity. |
| A `coder` request arrives, the fourth slot free, the line empty. | It names the other pair, so it opens a **fresh** switch — and the pair that just landed is 8 s old: 503 `switch_dwell` again. Two roles of one model ping-ponged, each round a load. That is the throughput limit of this port, and the harness's plan is what has to change, not the answer. |
| A cooperating local process takes the GPU mid-flight. | The first lease blocks the gate and **stops the model**: the streams running at that moment end mid-body, and that is all — the step ends that launch, so the permits of the streams that rode it mark nothing. Every new inference request is 503 `gpu_lease_active` with `Retry-After: 30`, refused before its body is read. The harness keeps its plan, backs off the stated 30 s, and resumes when the last lease ends and the remembered model is back. |
| The operator pauses loading in the tray and stops the model. | 503 `model_loading_paused`, **no** `Retry-After`. The next request can load a model after the operator clears the pause. |

## The checklist

- Read `GET /v1/models` per plan, invalidate on `created` — a catalog reload, the start
  included, moves it and a switch does not — and take names from `roles`,
  `id`, `model_key` and `aliases` — not from a hardcoded table.
- Route by role, group work by model, and count every name that is not the pair the port
  answers for as a switch that costs tens of seconds: a switch moves the slot facts of the
  serving row, so re-read the list for the fan-out capacity after one.
- Open no more streams than the row's capacity; treat `slots_full` as a queue signal
  (`Retry-After: 1`); send `id_slot` to a `pinned` row and to nobody else.
- Let streams finish: the slot is the backend's to release, not yours.
- Act on `code`, honour `Retry-After`, re-route on `stale_authority`, and stop retrying the
  503s that name no time.
- Keep the token in a secret store: not in prompts, logs, traces, metrics, fixtures,
  transcripts, reports, screenshots or commits.
- Plan against the limits of [the inference endpoint](../control-api.md#the-inference-endpoint),
  and set read timeouts to the load and the stream, not to the model name.
