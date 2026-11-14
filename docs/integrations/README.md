# Client integrations

The public inference port is the address a client sends work to. Two documents describe the
two shapes a public v1 ships examples for:

- [OpenAI-compatible chat clients](openai-clients.md) — one chat client: the base URL, the
  token, one completion, and the answers it has to be able to read.
- [An agent harness](agent-harnesses.md) — one harness: names models by role, fans work out
  over the slots of a launch, and streams.

An AI coding agent that uses a running Inference Brain as its model provider starts with
[for agents](for-agents.md): the base URL and key, model ids, streaming, tools, reasoning
fields, context limits, switches and the status codes, on one page. People who use the desktop
app read the [user manual](../user/README.md).

Everything here is generic. The host and port are the starter catalog's (`127.0.0.1:8081`),
the token is a placeholder (`$INFERENCE_BRAIN_TOKEN`), and the model names are the starter
catalog's key and alias (`example-gguf`, `default`) plus role names a reader invents
(`coder`, `fast`). The names this port knows are of that kind only — a catalog key, an
alias, the id a server reports, a role — and a harness of any shape, including one with
its own model-selection plugin, docks on this port as a plain client, and nothing about
it is required to use the port.

The rules are not restated here. The pages below are the reference; these documents show
the shape of a client that reads them.

| The fact | Where it is written |
| --- | --- |
| The port, its limits, and its one error shape | [the inference endpoint](../control-api.md#the-inference-endpoint) |
| The token, the `Host` and the `Origin` | [the token, the Host and the Origin](../control-api.md#the-token-the-host-and-the-origin), and the operator's side in [Guarding the public port](../operation.md#guarding-the-public-port-the-token-the-host-and-an-explicit-lan) |
| How a name in `model` is resolved, and what a switch costs | [the model a request names](../control-api.md#the-model-a-request-names) |
| The `code` words and their `Retry-After` | the table of [the inference endpoint](../control-api.md#the-inference-endpoint) |
| Slots, `id_slot` and `slot_admission` | [Parallel streams: the slot ledger](../control-api.md#parallel-streams-the-slot-ledger) |
| `GET /v1/models` and the keys of a row | [The gateway's own model list](../control-api.md#the-gateways-own-model-list) |
| The status and model documents of the control socket | [Status and model documents](../control-api.md#status-and-model-documents), [The roles table of the model document](../control-api.md#the-roles-table-of-the-model-document) |
| The phases a 503 names | [Hibernation phase](../architecture.md#hibernation-phase) and [hibernation](../hibernation.md) |
| What a client may set, and not | [`[settings]`](../configuration.md#settings) and [`[roles.<name>]`](../configuration.md#rolesname) |
| The routed switch, as an operator sees it | [The routed switch on the public inference port](../operation.md#the-routed-switch-on-the-public-inference-port) |

## The port in eight lines

- **One address across switches.** The port is the launch's public port —
  `[settings].default_port` when the request names none — and the host is the `--host` the
  row states (`127.0.0.1` when it states none). A model switch moves the process behind the
  address, not the address.
- **HTTP/1.1 only.** No TLS, so no ALPN; no HTTP/2, not by negotiation and not by the `PRI`
  preface; no socket upgrade. One request is one body, read whole.
- **Every peer presents the bearer token**, the clients on this machine included (R-8). The
  check runs after the request head and before the body is read.
- **A `model` name is read in tiers**: the catalog key, an alias, the id the server reports,
  a role name. A name the catalog does not have is a 404 that carries the list of the names
  it does.
- **A name that is routable and is not the pair this port answers for is a switch**: the
  endpoint is fenced, the port drains what is running, the named model is started in
  place of the one that ran, and the request is served after it. It costs the load of
  tens of seconds and never cuts a stream.
- **A role is a pair** — a model and a runtime mode of it — and the mode rides that switch.
  A plain key asks for no mode and is served by the mode that runs.
- **Refusals of the port have one shape**:
  `{"error":{"message":"…","type":"inference_gateway","code":"…"}}`, and a `Retry-After`
  when time is what cures the refusal. Act on `code`, not on the sentence.
- **The model's lifecycle is not on this port.** `/load`, `/unload`, `/models/load` and
  `/models/unload` are refused with a 409, and the daemon is driven over the control socket.

## Discovery: the base URL and the token

The port's address and its mode come from the control socket — `$XDG_RUNTIME_DIR/inference-brain/control.sock`,
the Linux default (`/run/user/<uid>/inference-brain/control.sock` or `/tmp/inference-brain-<uid>/control.sock` where that is not usable; `ib print-env` names the one in use), or the `$INFERENCE_BRAIN_SOCKET` of a run that moved it — and the token
comes from the OS keyring. Both are the operator's step, once, before a client is configured:

```bash
curl --unix-socket "$(ib print-env | sed -n 's/^SOCKET=//p')" http://localhost/gateway
ib gateway token
```

The clients that ship with Inference Brain (`ib`, the dashboard, the tray app) read the user
id of the process that serves the socket from the connection before they send a byte, and
refuse a socket served by a user who is neither the caller nor root (`refusing to talk to
<path>: it is served by user N ...`). `curl` makes no such check: where another account could
have made the directory, name a socket of your own.

The read answers `listening`, `address` (the bound host), `port`, `auth` (`token` or `off`)
and `lan_exposed`. **It never answers the token**: the read names the mode, and the value
lives in the keyring and in the memory of the run that read it. `ib gateway token` prints the
value to the operator's terminal — the one sanctioned door — and says in words when the
keyring holds none. The operator puts it in the client's configuration as
`Authorization: Bearer <token>`; it reaches no event, log, answer, document or commit.

The base URL an OpenAI-shaped client is given is therefore `http://<address>:<port>/v1`, and
the token is a secret of that configuration, in the same class as a cloud API key.

## What this port does not do

- It speaks **no dialect promise on the backend's behalf**. Every path the gateway does not
  answer itself reaches the running backend, so which OpenAI-shaped routes exist, and what
  each of them accepts, is the adapter's: see [Adapter differences](../configuration.md#adapter-differences).
  A chat-completions body is the common case, and equality between backends is not claimed.
- It **serves no web page to another origin**. No `Access-Control-*` header is ever sent, so a
  browser app on a foreign origin cannot read an answer; the `Origin` is held to the same name
  rule as the `Host`.
- It **gives no client an identity of its own**. In `token` mode the port has one
  credential of one kind, and every peer presents it, which is the reason a shared
  credential behind a local reverse proxy is a decision and not a detail
  ([the token, the Host and the Origin](../control-api.md#the-token-the-host-and-the-origin)).
- It **does not queue a model change you did not ask for**: while a model serves, a
  switch begins only from a request that names a target, and the dwell, the backoff and
  the per-minute cap answer a client that asks twice.
- It **never reads a control key out of a body**. Control rides the control socket; the port
  writes two members of a body and no others — the routed `model` id, and, on a launch that
  pins its slots, the `id_slot` it chose.
