# For agents: Inference Brain as your model provider

This page is for an AI coding agent (or the harness around one) that **uses** a running Inference
Brain as its OpenAI-compatible model provider. It is not for contributors to this repository; they
read [AGENTS.md](../../AGENTS.md). People read the [user manual](../user/README.md).

Everything here is a summary with links. The binding rules are in
[the inference endpoint](../control-api.md#the-inference-endpoint) and
[OpenAI-compatible chat clients](openai-clients.md); where this page and those disagree, they win.

## At a glance

| Need | Answer |
| --- | --- |
| Base URL | `http://127.0.0.1:8081/v1` by default (plain HTTP/1.1, no TLS). The person's Start screen shows the real one. |
| Auth | `Authorization: Bearer <key>` on every request, local clients included. |
| List models | `GET /v1/models`: never wakes, loads or waits for a model. |
| Chat | `POST /v1/chat/completions`, `"stream": true` for SSE. |
| Which model is loaded | `GET /v1/models`: the first entry, and `"loaded": true`. |
| Context available to one request | Use `slot_context` when present. Basalt also reports its per-request limit in `context_length`, `context_window` and `meta.n_ctx`. |
| Whether a model reads images | `vision` of its entry: `true`, `false`, or `null` when the engine decides. |
| Errors you act on | `error.code` and the `Retry-After` header. Never the sentence. |
| Lifecycle (start, stop, switch on purpose) | The control socket or the `ib` CLI, not the port. |

## Base URL and key

The address and the key are fixed per installation and survive model switches and restarts. Get
them from the person, or:

- the desktop app: Start, "Connect" card ("Copy address", "Copy key"), or Settings, "API";
- the CLI: `ib gateway token` prints the key to the terminal (on Windows
  `& "$env:LOCALAPPDATA\Inference Brain\ib.exe" gateway token`);
- the control socket: `GET /gateway` answers `listening`, `address`, `port`, `auth` (`token` or
  `off`) and `lan_exposed`, never the key ([discovery](README.md#discovery-the-base-url-and-the-token)).

Treat the key as a secret of the same class as a cloud API key: read it from the environment, keep
it out of prompts, logs, transcripts, commits and screenshots. With `auth` `off` no header is
needed. The port is HTTP/1.1 in the clear: an `https://` base URL, HTTP/2 or a browser page on
another origin will not work.

## Model ids

`GET /v1/models` lists one entry per served id and one per role:

```json
{"object": "list", "data": [
  {"id": "served-big", "object": "model", "owned_by": "inference-brain", "engine": "strata",
   "loaded": true, "model_key": "big", "context_window": 262144, "context_length": 262144,
   "meta": {"n_ctx": 262144}, "aliases": ["big-alias"], "roles": ["big-role"],
   "parallel_slots": null, "slot_context": null, "effective_slots": null,
   "slot_policy": null, "worker_pool": false, "slot_admission": "unbounded", "vision": true}
]}
```

- **What you may send in `model`**: the `model_key` (the catalog key, what the desktop shows as the
  model name), an entry of `aliases`, the `id` (the id the engine serves it under), or a role name
  from `roles`. Names are case-sensitive.
- **No `model`** (absent or `null`): the model that runs answers; while none runs, the one that
  would wake; else the catalog's default. This never triggers a switch away from a running model,
  which makes it the cheapest choice when any model will do.
- **A name the catalog does not have**: 404 `model_not_found`, and the answer's `data` is the list
  above. Read it, pick a name, retry. A model that cannot start as it is set up (its files are
  incomplete, or it needs preparing) is not listed and answers the same 404 until its owner fixes
  it in the desktop app.
- **A known model that is not loaded**: a switch (see below).
- `engine` is one of `llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata`, `polystrata`, `edge0`.
  What the request accepts beyond chat completions depends on it.
- `vision` says whether the model's launch reads images:
  - `true` when it loads a picture reader;
  - `false` when it runs without one (it cannot read an image sent to it: PolyStrata never does;
    an Edge0 model does while its images are on, which its page switches, and not otherwise);
  - `null` when the engine decides by the model whether it does and the port does not know
    (vLLM, FreeToken).
- A client that sends images picks an entry with `true`, and with `null` sends the image and
  reads the engine's answer.
- The first entry is the model the port answers for right now. After a switch, read the list
  again.
- For Basalt 0.6 and later the public context is the per-request ceiling. The model determines
  whether slots can share KV memory; `--kv-pool full` on 0.8 and later (or `--no-kv-pool`
  before) gives each slot the whole context and reports `replicated`. Basalt 0.8.0 sets the
  request count with `--max-running`. A build older than 0.6 divides the aggregate among slots
  unless launched with `--slot-full-context`.
- An explicit vLLM `--max-num-seqs` is reported as `effective_slots`.

Full semantics: [the gateway's own model list](../control-api.md#the-gateways-own-model-list).

## Chat completions

```bash
curl -sS "$IB_BASE_URL/chat/completions" \
  -H "Authorization: Bearer $IB_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"model":"big","messages":[{"role":"user","content":"Hello"}],"max_tokens":512}'
```

The gateway reads `model` (and `stream`, `id_slot`) and rewrites only `model` to the id the engine
serves; every other member reaches the engine as you wrote it. A body whose `messages` is empty or
holds a message whose `role` is not `system`, `developer`, `user`, `assistant`, `tool` or
`function` is refused with 400 `invalid_request`. A non-streamed answer is checked: if the engine
names another model than the one routed to, you get 502 `identity_mismatch`.

## Images

A request that carries an image (a content part of `messages` or of `input` whose `type` is
`image_url`, `image` or `input_image`) for a model whose entry says `"vision": false` is refused by
the gateway before anything is forwarded or switched: 400 `vision_unavailable`, no `Retry-After`.
The sentence names the model. Asking again with the image changes nothing, so do not retry it.
Either send the request without the image, or name a model whose entry says `"vision": true`. When
the model runs with images off, a person can switch on "Understand images (Vision)" on its page in
Inference Brain; an agent cannot. An entry with `"vision": null` (the engine decides by the model)
is sent the image as you wrote it, and its own answer is what you read.

An Edge0 model reads images when its page has "Understand images (Vision)" on (it is on when the
model was set up from a released folder that holds its picture reader, and the page switches it on
for any other Edge0 folder). The picture reader is a program that runs on the processor beside the
engine and takes no GPU memory. Edge0's server forwards the request to its engine unchanged. An
answer that comes back empty with a model that thinks is usually a small `max_tokens` spent on the reasoning,
not a refusal of the picture: raise `max_tokens`, or send `"reasoning_effort": "none"`. The
thinking level the person set on the model's page applies when a request names none.

`usage` in a non-streamed answer is the engine's own object.

## Streaming

Send `"stream": true` (a JSON boolean). The answer is relayed frame by frame as the engine writes
it; the gateway does not parse or rewrite a stream, and a streamed answer is not identity-checked.

For token counts in a stream, add `"stream_options": {"include_usage": true}`. The gateway passes
it through; whether and how the final chunk carries `usage` is the engine's behaviour and has not
been qualified per engine here.

## Tool calling and multi-step tool use

`tools`, `tool_choice` and the tool messages are passed through untouched; tool calling is the
engine's and the model's:

- **llama.cpp** answers `tools` from the model's own chat template.
- **vLLM** needs a tool-call parser at its start; the adapter adds one for the families vLLM has a
  parser for (`qwen3-coder`, `llama3`, `mistral`). For another family the person adds
  `--enable-auto-tool-choice` and a `--tool-call-parser` to the model's arguments; without them vLLM
  answers every request with `tools` with a 400. A model folder whose tokenizer lacks the token the
  family’s parser needs starts without tool calling. Mistral requires `[TOOL_CALLS]`. A recognized
  vLLM 0.34 Llama JSON parser accepts bare JSON. Older and unidentified Llama parser installations
  retain the `<|python_tag|>` check.
- **Strata** reads tool calls from the model's output itself. A call of a tool the request did not
  declare comes back as the text the model wrote, not as a `tool_calls` entry, and the answer names it
  in `strata_rejected_tool_calls` (Strata's default, which Inference Brain does not change).
- **Other engines**: not documented here; send one tool request and check before you depend on it.

The loop is the standard OpenAI one: send `tools`; when the answer's message carries `tool_calls`,
run them, append the assistant message and one `{"role": "tool", "tool_call_id": …, "content": …}`
per call, and send the whole conversation again. Keep the **same `model`** across the steps (a
different name is a switch, see below) and watch the conversation's size against
`context_length`. Source: [adapter differences](../configuration.md#adapter-differences).

## Reasoning (thinking) fields

Models that think may spend tokens on reasoning before the visible answer. The person sets each
model's default level on its page ("Thinking": Off, Short, Thorough); a request can ask for its
own. The field that asks differs by engine; these are the spellings Inference Brain's own quick
test uses to turn thinking off:

| Engine | Request member |
| --- | --- |
| llama.cpp, vLLM, FreeToken | `"chat_template_kwargs": {"enable_thinking": false}` |
| NInfer | `"enable_thinking": false` |
| Strata, PolyStrata, Edge0 | `"reasoning_effort": "none"` |

vLLM reads a thinking budget per request as `thinking_token_budget`. `reasoning_effort` is passed to
the engine as your field. Where the reasoning text appears in the answer depends on the engine;
OpenAI-style servers such as llama.cpp put it in `message.reasoning_content` (in a stream,
`delta.reasoning_content`) beside `content`. An answer with an empty `content` and
`finish_reason: "length"` means the budget went to thinking: raise `max_tokens` or lower the level.

The managed Strata Inkling and PolyStrata Groot/Inkling paths serve text. Read the active model’s `vision` field before sending images.

## Context limits

Plan the prompt plus `max_tokens` within one request’s context window. For Basalt,
`context_length`, `context_window` and `meta.n_ctx` report the per-request limit in tokens.
Other engines report the catalog context in those fields. Use `slot_context` when present to
account for a launch that shares the total between slots. The engine refuses requests over
its limit. Changes saved on an inactive model’s “Memory” control apply at its next start.

The current Linux NInfer build reports an unknown token pool and per-slot context. Its engine option budgets shared KV memory in bytes. The per-request context limit remains available in tokens.

## Switches, wakes and what they cost

One model runs per graphics card. A request that names another model of the catalog makes the port
**switch**: it stops admitting new work, lets running requests (streams included) finish, stops the
old engine, starts the named one and then serves your request. A sleeping model is **woken** by the
first request the same way. Both take tens of seconds, a very large model a few minutes; your
request waits (up to 1800 s) instead of failing. Set the HTTP read timeout to minutes, not seconds.

The answers that matter:

| Status | `code` | `Retry-After` | What to do |
| --- | --- | --- | --- |
| 503 | `model_switching` | 30 | A switch is in progress or did not start in its bound. Wait, retry. |
| 503 | `switch_dwell` | seconds left | The running model became ready less than 30 s ago and is busy. Retry later or name the running model. |
| 503 | `switch_backoff` | seconds left | A switch to that model failed in the last 30 s. Do not hammer it. |
| 503 | `switch_rate_limited` | seconds left | More than 6 switches started this minute. Slow down. |
| 503 | `gpu_lease_active` | 30 | Another program borrowed the card. Wait; the model comes back by itself. |
| 503 | `stopped_by_user` | none | An unload is in progress or the model is held stopped by a conditional unload. |
| 503 | `model_loading_paused` | none | The operator paused loading. Report that this request needs a load and wait for them to resume loading. |
| 503 | `model_unavailable`, `model_not_loaded`, `shutting_down` | usually none | The model failed to start or nothing runs. Report it; a bounded retry at most. |
| 503 | `stale_authority` | none | The launch your request was queued for is gone. Resend it. |
| 503 | `slots_full` | 1 | Every slot runs and 64 requests already wait. Back off briefly. |
| 504 | `queue_timeout` | none | Waited 1800 s. Something is wrong; report it. |
| 401 | `not_authorised` | none | Wrong or missing key. Fix the configuration, not the retry. |
| 400 | `vision_unavailable` | none | The request carries an image and the model reads none. Send it without the image, or to a model whose `vision` is `true`. |
| 404 | `model_not_found` | none | Unknown name; `data` lists the valid ones. |
| 409 | `model_not_served` | none | The catalog is set to `fixed` routing: name the loaded model or none. |
| 409 | `lifecycle_owned` | none | You called `/load` or `/unload` on the port; use the control socket. |

The memory check can also refuse a launch that would not fit; then the model that ran keeps running
and the refusal names `ib switch --override` (a person's decision, not an agent's). The whole table
is in [the inference endpoint](../control-api.md#the-inference-endpoint).

**Group your work by model.** Alternating two models request by request costs a full load each
time and runs into the dwell, the backoff and the per-minute cap. Finish the work for one model,
then move on; or send no `model` and use what runs. [Agent harnesses](agent-harnesses.md) describes
the pattern.

## Concurrency and queueing

- Requests for the model that runs are queued, not refused, while it is busy. How many run at once
  is the launch's slot count: `effective_slots` in the model's entry (`null` when the engine names no
  count), and `slot_admission` says how the port admits them (`pinned`, `count`, `emulated`,
  `unbounded`).
- Beyond the slots, up to 64 requests wait in line; past that, 503 `slots_full`.
- Do not send `id_slot` unless you know the launch is `pinned`; the port picks a slot for you.
- Parallel requests to **different** models do not run in parallel: each is a switch.

## Cancellation

The port has no cancel route. Closing the connection stops your client from reading, but the engine
keeps computing until it finishes the request, and the slot is released only then. Bound the cost
up front with `max_tokens`. A client that stops reading for 120 s is disconnected; the engine still
finishes.

## Health and status

- **Cheapest check, no side effects:** `GET /v1/models` with the key. It answers in every state
  (loading, sleeping, stopped, lent), never wakes a model and shows which one is `loaded`.
- **A port that does not answer at all** means the background service is not running; ask the
  person to open Inference Brain.
- **Full status** (on the same machine): `ib status` prints the control socket's `GET /status`
  (current model, startup state, transition, leases); `ib health` gives a short operator report.
- A 503 from the port carries the state in `error.code`, and a state refusal adds `status`,
  `ready` and a `hibernation` document beside `error`.

## CLI commands useful to an agent

`ib` is installed beside the app (`%LOCALAPPDATA%\Inference Brain\ib.exe` on Windows, `ib` on Linux).
Control commands talk to the local daemon over its control socket; they need no key.

| Command | Use |
| --- | --- |
| `ib status` | What runs and in which state. |
| `ib models` | The catalog's models, one tab-separated row each; needs no daemon. |
| `ib health` | Whether the daemon answers, the model, the GPU, the fallback. |
| `ib switch <model>` | Start a model on purpose before a batch of work. Returns after the spawn; wait for `ib status` to show it ready, or simply send the first request, which waits. |
| `ib start`, `ib unload`, `ib stop` | Load the last or default model; stop the model and load nothing; switch to the fallback. Change the person's machine only when you were asked to. |
| `ib events`, `ib logs`, `ib requests` | Lifecycle history, raw engine logs, control call history. |
| `ib print-env` | The resolved configuration, including the control socket path. |
| `ib gateway token` | Prints the key. Only to hand it to a client's configuration; never echo it into output you keep. |

The full list is `ib help`, described in [operation](../operation.md#commands) and
[model controls](../operation.md#model-controls).

## Do not

- Retry 503s that carry no `Retry-After` (`stopped_by_user`, `model_loading_paused`, a failed model) in a
  loop.
- Name a different model in every request.
- Use a 10-second timeout: a cold model takes longer.
- Put the key in a prompt, a file you commit, or a log.
- Call `/load`, `/unload`, `/models/load` or `/models/unload` on the port; they are 409.
