// What the Roles screen knows without drawing anything: the roles the daemon publishes, what a
// request to each of them costs, which roles share a model without sharing its mode, what a draft
// of a role may be saved as, and the example request an app is shown. Pure, so that a test can run
// it over every scenario file.
//
// The columns describe two different facts: the state of the model assigned to a role, and
// what the active public gateway will do when a request names that role.
import type { Dashboard, ModelRow } from '../../api';
import type { LiveState } from '../../app/liveState';
import type { GlyphName } from '../../components/state/glyphs';
import type { ModelItem } from '../models/items';
import type { RoutingWord } from '../settings/apiExamples';

/** One role as the dashboard carries it: the name apps send, the model it names, the mode it asks. */
export interface RoleEntry {
  readonly name: string;
  readonly model: string;
  readonly mode: string | null;
}

/** The runtime modes the daemon's tables hold (`DATA_MODE_WORDS`): the whole vocabulary of a role's mode. */
export const MODE_WORDS = ['fast', 'coding', 'thinking', 'deep', 'instruct'] as const;
export type ModeWord = (typeof MODE_WORDS)[number];

/** The names the screen suggests for a role: the jobs a harness has. The name itself is free text. */
export const SUGGESTED_NAMES = ['orchestrator', 'worker', 'coder', 'approval'] as const;

/** The longest role name the catalog takes (the limit of every catalog name). */
export const MAX_NAME_LENGTH = 96;

export function isModeWord(word: string): word is ModeWord {
  return MODE_WORDS.some((candidate) => candidate === word);
}

// --- the roles ------------------------------------------------------------------------------------

/** The roles of the catalog in name order, from both catalogs: what `GET /models` publishes. */
export function rolesOf(dashboard: Pick<Dashboard, 'models'>): readonly RoleEntry[] {
  return Object.entries(dashboard.models.roles)
    .map(([name, role]) => ({ name, model: role.model, mode: role.mode }))
    .sort((left, right) => (left.name < right.name ? -1 : left.name > right.name ? 1 : 0));
}

/**
 * The roles that ask the model of `draft` in a mode other than the draft's: a request that moves
 * between them restarts the model. The draft's own saved entry is not one of them.
 */
export function conflictsOf(roles: readonly RoleEntry[], draft: Draft): readonly RoleEntry[] {
  if (draft.model === '') return [];
  return roles.filter((role) => role.name !== draft.name && role.model === draft.model && role.mode !== draft.mode);
}

// --- what a request costs -------------------------------------------------------------------------

/** Why a role cannot be served now, in the daemon's own distinctions. */
export type Unusable = 'downloading' | 'missing' | 'engine' | 'mode' | 'unknown' | 'lent' | 'paused' | 'stopped' | 'unavailable' | 'fixed';

export type Cost =
  /** The model runs in the mode the role asks (or the role asks none): served as it is. */
  | { readonly kind: 'immediate' }
  /** The model is loading: the request is answered once it is ready. */
  | { readonly kind: 'waiting' }
  /** The model runs in another mode: it restarts. `seconds` is how long its last start took, when known. */
  | { readonly kind: 'restart'; readonly seconds: number | null }
  /** Another model runs: it is stopped and this one started. */
  | { readonly kind: 'switch' }
  /** Nothing runs: the request starts the model. */
  | { readonly kind: 'start' }
  /** The model sleeps: the request wakes it. */
  | { readonly kind: 'wake' }
  /** The approval sidecar serves the model on a port of its own; no switch of the main model. */
  | { readonly kind: 'ownPort'; readonly port: number | null }
  /** Loaded-model routing sends the request to the current or parked model and mode. */
  | { readonly kind: 'current'; readonly model: string; readonly state: Endpoint['state'] }
  | { readonly kind: 'unusable'; readonly why: Unusable; readonly mode?: string };

/** What the screen reads of the daemon to cost a role. */
export interface Context {
  readonly dashboard: Pick<Dashboard, 'status' | 'models' | 'runtime'>;
  /** The catalog rows with their state, by key (`buildItems` of the Models screen). */
  readonly items: ReadonlyMap<string, ModelItem>;
  readonly live: LiveState;
  readonly routing: RoutingWord;
  readonly listening: boolean;
}

type Refusal = Extract<Cost, { kind: 'unusable' }>;

/** Whether the gateway can use the configured target when it has to start it. */
function unusableOf(role: RoleEntry, item: ModelItem): Refusal | null {
  const row = item.row;
  if (role.mode !== null && row.runtime_mode_profile === null) return { kind: 'unusable', why: 'mode', mode: role.mode };
  if (item.download !== null) return { kind: 'unusable', why: 'downloading' };
  if (row.availability === 'missing' || row.availability === 'archived') return { kind: 'unusable', why: 'missing' };
  if (row.availability === 'backend-missing') return { kind: 'unusable', why: 'engine' };
  if (row.start_refused) return { kind: 'unusable', why: 'unavailable' };
  return null;
}

/** The seconds the running launch took to get ready, as a whole number; `null` when it says nothing. */
export function lastStartSeconds(dashboard: Pick<Dashboard, 'status'>): number | null {
  const milliseconds = dashboard.status.startup?.ready_ms ?? null;
  return milliseconds === null || milliseconds <= 0 ? null : Math.max(1, Math.round(milliseconds / 1000));
}

interface Endpoint {
  readonly key: string;
  readonly mode: string | null;
  readonly state: 'ready' | 'waiting' | 'sleeping';
}

function endpointOf({ dashboard, live }: Context): Endpoint | null {
  const { status, runtime } = dashboard;
  const { state, remembered_model: parked } = status.hibernation;
  if (state === 'sleeping' && parked !== null) return { key: parked, mode: null, state: 'sleeping' };
  const waiting = live.kind === 'loading' || live.kind === 'restoring' || state === 'saving' || state === 'waking';
  const key = status.model ?? (waiting ? (live.model?.key ?? null) : null);
  if (key === null || (!waiting && live.kind !== 'ready')) return null;
  const mode = runtime?.primary.model === key ? runtime.primary.mode : null;
  return { key, mode, state: waiting ? 'waiting' : 'ready' };
}

const SERVE_COSTS = { ready: 'immediate', waiting: 'waiting', sleeping: 'wake' } as const;

function needsChange(role: RoleEntry, endpoint: Endpoint): boolean {
  return role.model !== endpoint.key || (role.mode !== null && role.mode !== endpoint.mode);
}

function noEndpoint({ dashboard, live }: Context): Refusal {
  if (dashboard.status.model_loading_paused) return { kind: 'unusable', why: 'paused' };
  if (live.kind === 'stopped' && dashboard.status.hibernation.state === 'stopped') return { kind: 'unusable', why: 'stopped' };
  return { kind: 'unusable', why: 'unavailable' };
}

function loadedCost(role: RoleEntry, context: Context, endpoint: Endpoint): Cost {
  if (endpoint.state === 'sleeping' && context.dashboard.status.model_loading_paused) return { kind: 'unusable', why: 'paused' };
  if (!needsChange(role, endpoint)) return { kind: SERVE_COSTS[endpoint.state] };
  const name = context.items.get(endpoint.key)?.row.display_name ?? '';
  return { kind: 'current', model: name === '' ? endpoint.key : name, state: endpoint.state };
}

function routedCost(role: RoleEntry, context: Context, endpoint: Endpoint, item: ModelItem): Cost {
  const changes = needsChange(role, endpoint);
  if (changes || endpoint.state === 'sleeping') {
    const unusable = unusableOf(role, item);
    if (unusable !== null) return unusable;
  }
  if (changes && context.routing === 'fixed') return { kind: 'unusable', why: 'fixed' };
  if ((changes || endpoint.state === 'sleeping') && context.dashboard.status.model_loading_paused) return { kind: 'unusable', why: 'paused' };
  if (!changes) return { kind: SERVE_COSTS[endpoint.state] };
  if (role.model !== endpoint.key) return { kind: 'switch' };
  if (endpoint.state === 'sleeping') return { kind: 'start' };
  return { kind: 'restart', seconds: lastStartSeconds(context.dashboard) };
}

/** What a request to `role` costs, from the active gateway's routing word and launch state. */
export function costOf(role: RoleEntry, context: Context): Cost {
  const { dashboard, items, live, routing, listening } = context;
  const sidecar = dashboard.status.approval;
  if (sidecar.state === 'running' && sidecar.model === role.model) return { kind: 'ownPort', port: sidecar.port };
  if (!listening || live.kind === 'gone' || live.kind === 'connecting' || live.kind === 'reconnecting') return { kind: 'unusable', why: 'unavailable' };
  if (live.kind === 'lent') return { kind: 'unusable', why: 'lent' };
  const endpoint = endpointOf(context);
  if (endpoint === null) return noEndpoint(context);
  if (routing === 'loaded') return loadedCost(role, context, endpoint);
  const item = items.get(role.model);
  return item === undefined ? { kind: 'unusable', why: 'unknown' } : routedCost(role, context, endpoint, item);
}

// --- what a model is doing for a role -------------------------------------------------------------

/** The line under a role's model: the state it is in for the mode the role asks. */
export type ModelState =
  | { readonly kind: 'running' }
  | { readonly kind: 'loading' }
  | { readonly kind: 'restoring' }
  | { readonly kind: 'sleeping' }
  | { readonly kind: 'otherMode' }
  | { readonly kind: 'idle' }
  | { readonly kind: 'downloading'; readonly percent: number | null }
  | { readonly kind: 'missing' }
  | { readonly kind: 'engineMissing' }
  | { readonly kind: 'lent' }
  | { readonly kind: 'sidecar'; readonly port: number | null }
  | { readonly kind: 'unknown' };

export interface RoleView {
  readonly role: RoleEntry;
  /** The model's shown name, or its key when the catalog has no such row. */
  readonly modelName: string;
  /** The model's catalog row; `null` for a key the catalog does not have. */
  readonly row: ModelRow | null;
  readonly glyph: GlyphName;
  readonly cost: Cost;
  readonly state: ModelState;
}

function unusableState(why: Unusable, item: ModelItem | undefined): ModelState {
  if (why === 'downloading') return { kind: 'downloading', percent: item?.download?.percent ?? null };
  if (why === 'missing') return { kind: 'missing' };
  if (why === 'engine') return { kind: 'engineMissing' };
  if (why === 'lent') return { kind: 'lent' };
  if (why === 'unknown') return { kind: 'unknown' };
  return { kind: 'idle' };
}

function stateOf(role: RoleEntry, cost: Cost, item: ModelItem | undefined, context: Context): ModelState {
  if (cost.kind === 'ownPort') return { kind: 'sidecar', port: cost.port };
  if (item === undefined) return { kind: 'unknown' };
  const endpoint = endpointOf(context);
  if (endpoint?.key === role.model) {
    if (endpoint.state === 'ready') return { kind: needsChange(role, endpoint) ? 'otherMode' : 'running' };
    if (endpoint.state === 'sleeping') return { kind: 'sleeping' };
    return { kind: context.live.kind === 'restoring' ? 'restoring' : 'loading' };
  }
  if (context.live.kind === 'lent') return { kind: 'lent' };
  const unusable = unusableOf(role, item);
  return unusable === null ? { kind: 'idle' } : unusableState(unusable.why, item);
}

function glyphOf(cost: Cost, item: ModelItem | undefined): GlyphName {
  if (item === undefined) return 'none';
  if (cost.kind === 'ownPort') return 'ready';
  return item.glyph;
}

/** The table's row of `role`: its model, the glyph and state the model has for it, and the cost. */
export function viewOf(role: RoleEntry, context: Context): RoleView {
  const item = context.items.get(role.model);
  const cost = costOf(role, context);
  const name = item?.row.display_name ?? '';
  return {
    role,
    modelName: name === '' ? role.model : name,
    row: item?.row ?? null,
    glyph: glyphOf(cost, item),
    cost,
    state: stateOf(role, cost, item, context),
  };
}

// --- a draft --------------------------------------------------------------------------------------

/** A role being written: `name` is empty for a new one, `model` empty before one is chosen. */
export interface Draft {
  readonly name: string;
  readonly model: string;
  readonly mode: string | null;
}

export const EMPTY_DRAFT: Draft = { name: '', model: '', mode: null };

export function sameDraft(left: Draft, right: Draft): boolean {
  return left.name === right.name && left.model === right.model && left.mode === right.mode;
}

export type NameProblem = 'empty' | 'chars' | 'long' | 'taken' | 'clash';
export type ModelProblem = 'none' | 'unknown';

export interface Problems {
  readonly name: NameProblem | null;
  readonly model: ModelProblem | null;
}

const NAME_CHARS = /^[A-Za-z0-9._-]+$/;

/** The names a role may not take: a model's key or alias is what a request already resolves to first. */
function modelNames(rows: readonly ModelRow[]): ReadonlySet<string> {
  return new Set(rows.flatMap((row) => [row.key, row.alias]).filter((name) => name !== ''));
}

/**
 * What stops `draft` from being saved, as the daemon's loader would stop it, so that the person is
 * told at the field and not by a failed job. `existing` are the roles that are there now; a role that
 * is being edited keeps its own name, a new one cannot take a name that is in use.
 */
export function problemsOf(draft: Draft, input: { readonly isNew: boolean; readonly existing: readonly RoleEntry[]; readonly rows: readonly ModelRow[] }): Problems {
  const { isNew, existing, rows } = input;
  const name = draft.name;
  let nameProblem: NameProblem | null = null;
  if (isNew) {
    if (name.trim() === '') nameProblem = 'empty';
    else if (!NAME_CHARS.test(name) || /^\.+$/.test(name)) nameProblem = 'chars';
    else if (name.length > MAX_NAME_LENGTH) nameProblem = 'long';
    else if (existing.some((role) => role.name === name)) nameProblem = 'taken';
    else if (modelNames(rows).has(name)) nameProblem = 'clash';
  }
  let modelProblem: ModelProblem | null = null;
  if (draft.model === '') modelProblem = 'none';
  else if (!rows.some((row) => row.key === draft.model)) modelProblem = 'unknown';
  return { name: nameProblem, model: modelProblem };
}

export function hasProblem(problems: Problems): boolean {
  return problems.name !== null || problems.model !== null;
}

/** The modes a role may ask of `row`: none for a model that applies no mode, else the daemon's words and the one in use. */
export function modesOf(row: ModelRow | undefined, current: string | null): readonly string[] {
  if (row === undefined || row.runtime_mode_profile === null) return [];
  return current !== null && !isModeWord(current) ? [...MODE_WORDS, current] : MODE_WORDS;
}

/** The draft after the model changed: a mode the new model does not have is dropped, not kept in secret. */
export function withModel(draft: Draft, key: string, rows: readonly ModelRow[]): Draft {
  const row = rows.find((candidate) => candidate.key === key);
  const kept = draft.mode !== null && modesOf(row, draft.mode).includes(draft.mode) ? draft.mode : null;
  return { ...draft, model: key, mode: kept };
}

// --- the example request --------------------------------------------------------------------------

/** What stands where the key would: the example never carries it, and says so. */
export const KEY_PLACEHOLDER = '<key>';

/** The route of chat requests, under the address's `/v1`. */
const CHAT_ROUTE = '/chat/completions';
const V1 = '/v1';

/** The example in three parts: what comes before the role's name, the name as it is written, what follows. */
export interface ExampleParts {
  readonly head: string;
  readonly role: string;
  readonly tail: string;
}

/**
 * The example request an app is shown for `role`: the method and the address with the public port's
 * current host and port (`address` ends in `/v1`), the key's place when the port asks for one, and
 * the body with the role as `model`. Without an address it says the path alone. The parts are what
 * is drawn (the role's name stands out) and, joined, what is copied.
 */
export function exampleParts(input: { readonly role: string; readonly address: string | null; readonly keyNeeded: boolean }): ExampleParts {
  const { role, address, keyNeeded } = input;
  const target = address === null ? `${V1}${CHAT_ROUTE}` : `${address}${CHAT_ROUTE}`;
  const head = [`POST ${target}`, ...(keyNeeded ? [`Authorization: Bearer ${KEY_PLACEHOLDER}`] : []), '{', '  "model": '].join('\n');
  const tail = [',', '  "messages": [', '    { "role": "user",', '      "content": "Hi" }', '  ]', '}'].join('\n');
  return { head, role: JSON.stringify(role), tail };
}

/** The example as text, for the clipboard. */
export function exampleRequest(input: { readonly role: string; readonly address: string | null; readonly keyNeeded: boolean }): string {
  const parts = exampleParts(input);
  return `${parts.head}${parts.role}${parts.tail}`;
}
