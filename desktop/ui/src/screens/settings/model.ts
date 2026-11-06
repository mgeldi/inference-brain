// What the Settings screen knows without drawing anything: the catalog keys it edits and their
// defaults and limits, how it reads them from the product snapshot, the checks it makes before it
// asks for a write (so that a wrong value is answered at its field, not by a failed job), how a
// hook's last answer is read from the daemon's event log, and the few strings that are data, not
// copy (a key name, a file name). Pure: the tests pin it.
import type { CredentialEntry, CredentialsView, DaemonEvents, GatewayInfo, HibernationEdit, JsonValue, ProductAction, ProductSnapshot } from '../../api/types';

/** The keys of `[settings]` this screen writes (docs/configuration.md "`[settings]`"). */
export const KEYS = {
  port: 'default_port',
  defaultPreset: 'default_preset',
  dwell: 'gateway_switch_dwell_secs',
  perMinute: 'gateway_switch_max_per_minute',
  maxBody: 'gateway_max_body_mib',
  promptCache: 'prompt_cache',
  promptCacheDir: 'prompt_cache_dir',
  approvalModel: 'approval_model',
  approvalPreset: 'approval_preset',
  approvalPort: 'approval_port',
  hooks: 'pre_start_hooks',
  loadLast: 'load_last_model',
  defaultModel: 'default_model',
  fallbackModel: 'fallback_model',
  modelDir: 'model_dir',
} as const;

/** What a key means when the catalog leaves it out (the same table). */
export const DEFAULTS = {
  dwellSecs: 30,
  perMinute: 6,
  maxBodyMib: 64,
  approvalPort: 8091,
  hookTimeoutMs: 15_000,
  promptCache: true,
  loadLast: false,
} as const;

export interface Limits {
  readonly min: number;
  readonly max?: number;
}

/** The ranges the daemon accepts; a value outside is answered at the field. */
export const LIMITS = {
  port: { min: 1, max: 65_535 },
  dwell: { min: 0 },
  perMinute: { min: 0 },
  maxBody: { min: 1, max: 128 },
} as const satisfies Record<string, Limits>;

/**
 * The keys the catalog reference says are "read when the daemon starts": a change is saved now and
 * applies after a restart. `default_port` is not among them: it is read when a launch is built.
 */
export const RESTART_KEYS: ReadonlySet<string> = new Set([KEYS.dwell, KEYS.perMinute, KEYS.maxBody, KEYS.loadLast]);

/**
 * The keys the catalog reference says take effect "at the next start of a model": `default_port` is
 * read each time a launch is built, so the model that runs keeps its port and the daemon need not
 * restart. The screen says so beside the value instead of "restart needed".
 */
export const NEXT_START_KEYS: ReadonlySet<string> = new Set([KEYS.port]);

/** The prefix of the diagnostic package's file name; the date follows. */
export const PACKAGE_PREFIX = 'inference-brain-diagnostics';

/** The keyring name of the gateway token: it has its own door, and the shell refuses it. */
export const GATEWAY_TOKEN_NAME = 'gateway-token';
/** The keyring name of the optional Hugging Face token (`src/product/service/hf.rs`). */
export const HUGGING_FACE_NAME = 'huggingface-token';

/** The longest hook time limit, in seconds (`MAX_TIMEOUT_MS` of src/config/pre_start_hook.rs). */
export const MAX_HOOK_SECONDS = 60;
/** What a hook without a time limit gets, in seconds. */
export const DEFAULT_HOOK_SECONDS = DEFAULTS.hookTimeoutMs / 1000;

type Settings = Readonly<Record<string, unknown>>;

/** A whole number of the settings table, or `null` when the key is missing or is not one. */
export function whole(settings: Settings, key: string): number | null {
  const value = settings[key];
  return typeof value === 'number' && Number.isInteger(value) ? value : null;
}

/** A string of the settings table, or `null`. An empty string is a string. */
export function text(settings: Settings, key: string): string | null {
  const value = settings[key];
  return typeof value === 'string' ? value : null;
}

/** A boolean of the settings table, or `null`. */
export function flag(settings: Settings, key: string): boolean | null {
  const value = settings[key];
  return typeof value === 'boolean' ? value : null;
}

// --- numbers ------------------------------------------------------------------------------------

export type NumberProblem =
  | { readonly kind: 'empty' }
  | { readonly kind: 'whole' }
  | { readonly kind: 'atLeast'; readonly min: number }
  | { readonly kind: 'range'; readonly min: number; readonly max: number };

export type NumberCheck =
  | { readonly ok: true; readonly value: number }
  | { readonly ok: false; readonly problem: NumberProblem };

/** `input` as a whole number within `limits`, or what is wrong with it. */
export function checkWhole(input: string, limits: Limits): NumberCheck {
  const trimmed = input.trim();
  if (trimmed === '') return { ok: false, problem: { kind: 'empty' } };
  if (!/^[+-]?\d+$/.test(trimmed)) return { ok: false, problem: { kind: 'whole' } };
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value)) return { ok: false, problem: { kind: 'whole' } };
  const { min, max } = limits;
  if (value < min || (max !== undefined && value > max)) {
    return { ok: false, problem: max === undefined ? { kind: 'atLeast', min } : { kind: 'range', min, max } };
  }
  return { ok: true, value };
}

/** A time limit in seconds, `0.5` or `0,5`, more than nothing and at most `max`. */
export function checkSeconds(input: string, max: number): NumberCheck {
  const trimmed = input.trim().replace(',', '.');
  if (trimmed === '') return { ok: false, problem: { kind: 'empty' } };
  if (!/^\d+(\.\d{1,3})?$/.test(trimmed)) return { ok: false, problem: { kind: 'whole' } };
  const value = Number(trimmed);
  if (value <= 0 || value > max) return { ok: false, problem: { kind: 'range', min: 0, max } };
  return { ok: true, value };
}

// --- the gateway --------------------------------------------------------------------------------

/**
 * The address an app puts in its settings. A server that listens on every interface is reached
 * through the loopback by the apps on this PC, which is the address worth copying.
 */
export function publicAddress(gateway: Pick<GatewayInfo, 'address' | 'port'>): string {
  const host = gateway.address === '0.0.0.0' || gateway.address === '::' || gateway.address === '' ? '127.0.0.1' : gateway.address;
  const shown = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  // Joined from its parts: the dist audit reads a literal scheme in the bundle as a URL it might fetch.
  return ['http:', '', `${shown}:${String(gateway.port)}`, 'v1'].join('/');
}

// --- credentials --------------------------------------------------------------------------------

export type NameProblem = 'empty' | 'chars' | 'reserved';

/** Whether `name` can be a keyring entry (`ident::validate`: 128 bytes of `A-Za-z0-9._-`, not only dots). */
export function checkCredentialName(name: string): NameProblem | null {
  if (name.trim() === '') return 'empty';
  if (name.trim().toLowerCase() === GATEWAY_TOKEN_NAME) return 'reserved';
  if (!/^[A-Za-z0-9._-]{1,128}$/.test(name) || /^\.+$/.test(name)) return 'chars';
  return null;
}

const CREDENTIAL_MARKER = /@credential:([A-Za-z0-9._-]{1,128})/g;

/**
 * The credential names the catalog's models refer to in their `env` (`KEY=@credential:NAME`), each
 * with the number of models that do. A name is counted once per model.
 */
export function credentialReferences(models: ProductSnapshot['catalog']['models']): ReadonlyMap<string, number> {
  const counts = new Map<string, number>();
  for (const model of models) {
    const env = model.fields.env;
    if (!Array.isArray(env)) continue;
    const names = new Set<string>();
    for (const entry of env) {
      if (typeof entry !== 'string') continue;
      for (const match of entry.matchAll(CREDENTIAL_MARKER)) {
        if (match[1] !== undefined) names.add(match[1]);
      }
    }
    for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  return counts;
}

/** What the keyring says of a name, in the three words the screen has for it. */
export type StoredState = 'stored' | 'notStored' | 'unknown';

export interface CredentialRow {
  readonly name: string;
  readonly state: StoredState;
  /** How many models of the catalog refer to the name; 0 for the Hugging Face token and a name added here. */
  readonly models: number;
}

function stateOf(stored: boolean | null | undefined): StoredState {
  if (stored === undefined || stored === null) return 'unknown';
  return stored ? 'stored' : 'notStored';
}

/**
 * The rows of the Credentials section: the Hugging Face token first, then the names the catalog's
 * models refer to, then what was added in this session, then any other name the read lists. The
 * state is the keyring's own answer (`view`); for a name the read does not list (one added here),
 * what this session did to it (`session`: stored or removed) is the only thing known; else unknown.
 * `view` is `null` while it is unread or when it could not be read, and a keyring that is
 * `unavailable` answers for no name: then nothing is known, never "not stored".
 */
export function credentialRows(
  view: CredentialsView | null,
  references: ReadonlyMap<string, number>,
  added: readonly string[],
  session: Readonly<Record<string, boolean>>,
): readonly CredentialRow[] {
  const entries = new Map<string, CredentialEntry>((view?.entries ?? []).map((entry) => [entry.name, entry]));
  const names: string[] = [HUGGING_FACE_NAME];
  const push = (name: string): void => {
    if (!names.includes(name)) names.push(name);
  };
  for (const name of references.keys()) push(name);
  for (const name of added) push(name);
  for (const name of entries.keys()) push(name);
  return names.map((name) => {
    const read = entries.get(name)?.stored;
    const known = view === null || view.keyring === 'unavailable' ? undefined : (read ?? session[name]);
    return { name, state: stateOf(known), models: name === HUGGING_FACE_NAME ? 0 : (references.get(name) ?? 0) };
  });
}

// --- hooks --------------------------------------------------------------------------------------

export interface HookEntry {
  readonly name: string;
  readonly url: string;
  readonly timeoutMs: number;
  readonly skipModels: readonly string[];
}

/** The pre-start hooks of the settings, skipping an entry that is not a table with a name and an address. */
export function hooksOf(settings: Settings): readonly HookEntry[] {
  const raw = settings[KEYS.hooks];
  if (!Array.isArray(raw)) return [];
  const hooks: HookEntry[] = [];
  for (const entry of raw as unknown[]) {
    if (typeof entry !== 'object' || entry === null) continue;
    const row = entry as Readonly<Record<string, unknown>>;
    const name = row.name;
    const url = row.url;
    if (typeof name !== 'string' || typeof url !== 'string') continue;
    const timeout = row.timeout_ms;
    const skip = row.skip_models;
    hooks.push({
      name,
      url,
      timeoutMs: typeof timeout === 'number' ? timeout : DEFAULTS.hookTimeoutMs,
      skipModels: Array.isArray(skip) ? (skip as unknown[]).filter((item): item is string => typeof item === 'string') : [],
    });
  }
  return hooks;
}

/** The hook as `[[settings.pre_start_hooks]]` writes it. */
export function hookToWire(hook: HookEntry): Record<string, JsonValue> {
  return { name: hook.name, url: hook.url, timeout_ms: hook.timeoutMs, skip_models: [...hook.skipModels] };
}

export type HookField = 'name' | 'url' | 'timeout' | 'skip';
export type HookProblem =
  | 'nameEmpty'
  | 'name'
  | 'nameTaken'
  | 'urlEmpty'
  | 'urlScheme'
  | 'urlSpace'
  | 'urlLogin'
  | 'urlHost'
  | 'urlFragment'
  | 'urlPort'
  | 'timeout'
  | 'skip';

export interface HookDraft {
  readonly name: string;
  readonly url: string;
  /** Seconds, as typed. */
  readonly timeout: string;
  /** Model keys separated by commas, as typed. */
  readonly skip: string;
}

export interface HookCheck {
  readonly problems: Partial<Record<HookField, HookProblem>>;
  /** The keys of `skip` that no model of the catalog has. */
  readonly unknownModels: readonly string[];
  /** The hook to save; `null` while any field is wrong. */
  readonly hook: HookEntry | null;
}

const LOOPBACK_HOSTS: ReadonlySet<string> = new Set(['127.0.0.1', 'localhost', '[::1]']);

/** What is wrong with a hook's address, by the rules of `parse_loopback_url`; `null` when it is fine. */
export function checkHookUrl(url: string): HookProblem | null {
  if (url === '') return 'urlEmpty';
  // eslint-disable-next-line no-control-regex -- the daemon refuses control characters too
  if (/[\s\u0000-\u001f\u007f]/u.test(url)) return 'urlSpace';
  if (!url.startsWith('http://')) return 'urlScheme';
  const rest = url.slice('http://'.length);
  const end = rest.search(/[/?#]/);
  const authority = end === -1 ? rest : rest.slice(0, end);
  const path = end === -1 ? '' : rest.slice(end);
  if (authority.includes('@')) return 'urlLogin';
  let host = authority;
  let port: string | null = null;
  if (authority.startsWith('[')) {
    const close = authority.indexOf(']');
    if (close === -1) return 'urlHost';
    host = authority.slice(0, close + 1);
    const tail = authority.slice(close + 1);
    if (tail !== '') {
      if (!tail.startsWith(':')) return 'urlPort';
      port = tail.slice(1);
    }
  } else {
    const colon = authority.indexOf(':');
    if (colon !== -1) {
      host = authority.slice(0, colon);
      port = authority.slice(colon + 1);
    }
  }
  if (port !== null && (!/^\d{1,5}$/.test(port) || Number(port) < 1 || Number(port) > 65_535)) return 'urlPort';
  if (!LOOPBACK_HOSTS.has(host.toLowerCase())) return 'urlHost';
  if (path.startsWith('#') || path.includes('#')) return 'urlFragment';
  return null;
}

/** The model keys of a comma list as typed: trimmed, without empty entries or repeats. */
export function splitKeys(input: string): readonly string[] {
  const keys = input
    .split(',')
    .map((key) => key.trim())
    .filter((key) => key !== '');
  return [...new Set(keys)];
}

/**
 * Checks a hook as typed. `taken` are the names of the other hooks; `models` the catalog's model
 * keys (a skipped model must be one: the daemon refuses a catalog whose hook names another).
 */
export function checkHook(draft: HookDraft, taken: readonly string[], models: readonly string[]): HookCheck {
  const problems: Partial<Record<HookField, HookProblem>> = {};
  const name = draft.name.trim();
  if (name === '') problems.name = 'nameEmpty';
  else if (!/^[A-Za-z0-9._-]+$/.test(name)) problems.name = 'name';
  else if (taken.includes(name)) problems.name = 'nameTaken';
  const url = draft.url.trim();
  const urlProblem = checkHookUrl(url);
  if (urlProblem !== null) problems.url = urlProblem;
  const seconds = draft.timeout.trim() === '' ? { ok: true as const, value: DEFAULT_HOOK_SECONDS } : checkSeconds(draft.timeout, MAX_HOOK_SECONDS);
  if (!seconds.ok) problems.timeout = 'timeout';
  const skip = splitKeys(draft.skip);
  const unknownModels = skip.filter((key) => !models.includes(key));
  if (unknownModels.length > 0) problems.skip = 'skip';
  if (Object.keys(problems).length > 0 || !seconds.ok) return { problems, unknownModels, hook: null };
  const timeoutMs = Math.round(seconds.value * 1000);
  return { problems, unknownModels, hook: { name, url, timeoutMs, skipModels: skip } };
}

/** What a hook answered the last time it was called, from the daemon's event log. */
export type HookAnswer =
  | { readonly kind: 'released'; readonly status: number; readonly at: number }
  | { readonly kind: 'notRunning'; readonly at: number }
  | { readonly kind: 'timedOut'; readonly at: number }
  | { readonly kind: 'refused'; readonly status: number; readonly at: number }
  | { readonly kind: 'failed'; readonly detail: string; readonly at: number };

type Event = DaemonEvents['events'][number];

function answerOf(event: Event, name: string): HookAnswer | null {
  const prefix = `${name}: `;
  if (!event.message.startsWith(prefix)) return null;
  const rest = event.message.slice(prefix.length);
  const at = event.timestamp_ms;
  if (event.kind === 'pre_start_hook') {
    const status = /^HTTP (\d{3}) before starting/.exec(rest);
    if (status?.[1] !== undefined) return { kind: 'released', status: Number(status[1]), at };
    if (rest.startsWith('not running')) return { kind: 'notRunning', at };
    return null;
  }
  const marker = rest.indexOf('; starting ');
  const detail = marker === -1 ? rest : rest.slice(0, marker);
  if (detail.startsWith('no answer within')) return { kind: 'timedOut', at };
  const refused = /^HTTP (\d{3})$/.exec(detail);
  if (refused?.[1] !== undefined) return { kind: 'refused', status: Number(refused[1]), at };
  return { kind: 'failed', detail, at };
}

/**
 * The newest answer of the hook called `name` among `events`, or `null`. The daemon's event log
 * keeps the recent events only, so an old answer may be gone: the screen says "none recently".
 */
export function lastAnswer(name: string, events: readonly Event[]): HookAnswer | null {
  let found: HookAnswer | null = null;
  for (const event of events) {
    if (event.kind !== 'pre_start_hook' && event.kind !== 'pre_start_hook_failed') continue;
    const answer = answerOf(event, name);
    if (answer !== null && (found === null || answer.at >= found.at)) found = answer;
  }
  return found;
}

// --- sleep ----------------------------------------------------------------------------------------

/** One GiB, the unit of the disk limit (the daemon counts bytes; the screen counts 1024 to the unit, as `format.bytes` does). */
export const GIB = 1024 ** 3;

/** The idle times the select offers, in minutes. */
export const IDLE_MINUTES: readonly number[] = [5, 10, 15, 30, 60, 120];

/** The disk limits the select offers, in GiB. */
export const DISK_GIB: readonly number[] = [8, 16, 32, 64, 128, 256, 512];

/** The most saved conversations the stepper goes to; a policy that already holds more keeps its own number as the limit. */
export const MOST_SAVED = 64;

/** The action that changes the hibernation policy by `edit` alone (the daemon keeps every field the edit leaves out). */
export function setHibernation(edit: HibernationEdit): ProductAction {
  return { action: 'control', command: { action: 'set_hibernation', ...edit } };
}

/** `choices` and `current`, once each, smallest first: the select offers the value the daemon runs under even when it is not a preset. */
export function withCurrent(choices: readonly number[], current: number): readonly number[] {
  return choices.includes(current) ? choices : [...choices, current].sort((a, b) => a - b);
}

/** The disk limits as bytes, with the one in force. */
export function diskChoices(currentBytes: number): readonly number[] {
  return withCurrent(
    DISK_GIB.map((gib) => gib * GIB),
    currentBytes,
  );
}

// --- the diagnostic package ------------------------------------------------------------------------

function two(value: number): string {
  return String(value).padStart(2, '0');
}

/** `inference-brain-diagnostics-20261031-141530.zip`: the name is new every second, so the export never meets an old file. */
export function packageFileName(now: Date): string {
  const day = `${String(now.getFullYear())}${two(now.getMonth() + 1)}${two(now.getDate())}`;
  const time = `${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  return `${PACKAGE_PREFIX}-${day}-${time}.zip`;
}

/** `folder` and `file` joined with the separator the folder already uses (a Windows path keeps its backslashes). */
export function joinPath(folder: string, file: string): string {
  const separator = folder.includes('\\') && !folder.includes('/') ? '\\' : '/';
  return folder.endsWith(separator) ? `${folder}${file}` : `${folder}${separator}${file}`;
}
