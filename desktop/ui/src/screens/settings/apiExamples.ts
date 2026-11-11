// The words a harness copies out of the API section: a chat request against the public port, a
// control call over the socket, and a Python client. Pure, so that a test can run it over an address
// and a socket and see what comes out.
//
// What goes in is what the window reads live: `address` is the port's own `http://<host>:<port>/v1`
// (`publicAddress` of `model.ts`) and `socket` is `paths.socket` of the product snapshot. What never
// goes in is a key: the examples name `KEY_PLACEHOLDER`, the value a client is configured with, and
// the real token reaches no example, no text and no screenshot (docs/integrations/openai-clients.md
// writes the same placeholder for the same reason). A body is spelled as `docs/control-api.md` spells
// it, and a `model` of `null` is no `model` at all: the port answers for the model that runs.
import type { MessageKey } from '../../i18n';

/** The value an example writes where a key belongs; the person puts their own there. */
export const KEY_PLACEHOLDER = '$IB_KEY';

/** The message that words one routing word of `[settings].gateway_routing`. */
export type RoutingWord = 'route' | 'fixed' | 'loaded';

/** The three words, in the order the section lists them. */
export const ROUTING_WORDS: readonly RoutingWord[] = ['route', 'fixed', 'loaded'];

const ROUTING_KEYS: Readonly<Record<RoutingWord, MessageKey>> = {
  route: 'settings.api.routingRoute',
  fixed: 'settings.api.routingFixed',
  loaded: 'settings.api.routingLoaded',
};

/**
 * The routing word of a catalog: `[settings].gateway_routing`, read as the daemon reads it — the
 * word the catalog wrote, and `route` where it wrote none (docs/configuration.md, the row's default).
 */
export function routingOf(settings: Readonly<Record<string, unknown>>): RoutingWord {
  const word = settings.gateway_routing;
  return ROUTING_WORDS.find((entry) => entry === word) ?? 'route';
}

/** The message that says what `word` means for the `model` field. */
export function routingKey(word: RoutingWord): MessageKey {
  return ROUTING_KEYS[word];
}

/** One control route a harness needs, with the body its caller sends and the sentence that says what it is for. */
export interface ControlRoute {
  /** The route as `docs/control-api.md` spells it: the method and the path. */
  readonly name: string;
  /** The body or the query a caller puts in, in the reference's own shape; `null` when the route asks for none. */
  readonly body: string | null;
  /** The message that says, in one line, what the route is for. */
  readonly key: MessageKey;
}

/**
 * The handful of routes a harness on this PC needs, in the order of the reference's own tables
 * (reads, lifecycle, leases, energy, events). Names and bodies are the reference's; the sentence
 * beside each is the window's.
 */
export const CONTROL_ROUTES: readonly ControlRoute[] = [
  { name: 'GET /status', body: null, key: 'settings.api.routeStatus' },
  { name: 'POST /switch', body: '{"model": "…", "preset": "…", "port": 8081}', key: 'settings.api.routeSwitch' },
  { name: 'POST /unload', body: null, key: 'settings.api.routeUnload' },
  { name: 'POST /lease', body: '{"holder": "…", "pid": 0, "reason": "…"}', key: 'settings.api.routeLease' },
  { name: 'POST /lease/release', body: '{"lease_id": "…"}', key: 'settings.api.routeRelease' },
  { name: 'GET /energy/history', body: 'from_ms, to_ms, step', key: 'settings.api.routeEnergy' },
  { name: 'GET /events', body: null, key: 'settings.api.routeEvents' },
];

/**
 * The chat request: one `POST` to `/v1/chat/completions` of the live address, the key as the
 * placeholder, and the model the window knows — or no `model` at all, which the port answers for the
 * model that runs.
 */
export function chatExample(address: string, model: string | null, windows = false): string {
  const body = model === null
    ? '{"messages":[{"role":"user","content":"Hello"}]}'
    : `{"model":${JSON.stringify(model)},"messages":[{"role":"user","content":"Hello"}]}`;
  if (windows) return [
    `Invoke-RestMethod -Method Post -Uri '${address.replaceAll("'", "''")}/chat/completions' \``,
    '  -Headers @{ Authorization = "Bearer $env:IB_KEY" } `',
    "  -ContentType 'application/json' `",
    `  -Body '${body.replaceAll("'", "''")}'`,
  ].join('\n');
  return [
    `curl -sS ${address}/chat/completions \\`,
    `  -H "Authorization: Bearer ${KEY_PLACEHOLDER}" \\`,
    `  -H 'Content-Type: application/json' \\`,
    `  -d '${body}'`,
  ].join('\n');
}

/** The read a tool on this PC makes first: the status over the live socket, with no key in sight. */
export function statusExample(socket: string, windows = false): string {
  if (windows) return `$env:INFERENCE_BRAIN_SOCKET = '${socket.replaceAll("'", "''")}'\n& "$env:LOCALAPPDATA\\Inference Brain\\ib.exe" status`;
  return `curl --unix-socket "${socket}" http://localhost/status`;
}

/** The environment variable the Python example reads the key from: the placeholder without its `$`. */
export const KEY_VARIABLE = KEY_PLACEHOLDER.slice(1);

/**
 * The same chat through the OpenAI client for Python: the live address as `base_url`, the key read
 * from the environment (Python expands no `$`), and the model the window knows — or, when it knows
 * none, the first name `GET /v1/models` lists, which is the model the port answers for.
 */
export function pythonExample(address: string, model: string | null): string {
  const chosen = model === null ? 'client.models.list().data[0].id' : `"${model}"`;
  return [
    'import os',
    'from openai import OpenAI',
    '',
    `client = OpenAI(base_url="${address}", api_key=os.environ["${KEY_VARIABLE}"])`,
    'answer = client.chat.completions.create(',
    `    model=${chosen},`,
    '    messages=[{"role": "user", "content": "Hello"}],',
    ')',
    'print(answer.choices[0].message.content)',
  ].join('\n');
}
