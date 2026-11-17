// What the fixture does for the model page: a preview that follows the model asked for (its file,
// its engine, the settings its catalog row has saved and the ones staged), the effect of saving a row
// and the memory a restarted launch has. FIXTURE-ONLY: nothing here is in the production bundle (the
// dist audit finds no trace of it), and nothing in it computes what the library would: the real
// estimate, knob states and arguments are `desktop::preview`'s. The numbers are the daemon's
// published estimate for a row that has never run (`launch::estimate`): the weights on disk, a
// fixed 2 GiB and 16 KiB of KV cache per context token, judged against the scenario's card.
//
// Two fixture-only switches: `?gpu=<GB>` makes the card that size (a smaller card shows "does not
// fit" for a model that fits the scenario's), and a model named in `RAW_ARGS` carries raw cache
// arguments, so that a typed edit of the cache precision lifts them (the one-time argument diff).
import type { ArgvDiff, GpuFacts, IdentityChange, KnobEdit, KnobState, ProfilePreview } from './preview';
import { ENGINE_ALLOWANCE_MIB, TOKENS_PER_KV_MIB } from './preview';
import { cacheRatio } from './fixturePreview';
import { modelFormatCode } from './engines';
import { isProgramMissing, kindLabel } from './fixtureEngines';
import { verdictOf } from './fixturePreview';
import type { Dashboard, JsonValue, ModelRow, ProductAction, ProductSnapshot, RuntimeRegistration } from './types';
import type { StagedReader } from './vision';
import { MIB_PER_GIB } from '../lib/size';

type Table = Readonly<Record<string, unknown>>;

/** Raw arguments a fixture row carries in its catalog, by model key: the cache precision, written by
 * hand, or nothing at all — a row named with an empty list is one whose typed edit reports a lift that
 * changes no argument. */
export const RAW_ARGS: Readonly<Record<string, readonly string[]>> = {
  'gale-code-24b': ['--jinja', '-ctk', 'q8_0', '-ctv', 'q8_0'],
  // A row with no raw arguments, whose typed edit reports a lift that changes nothing: the one-time
  // argument diff the daemon answers for such a row is `from: []` and `to: []`, with the lifted
  // arguments named, so the page has nothing to show and saves the typed edit directly.
  'dune-scout-17b': [],
};

/**
 * The most tokens the model file of a fixture row states (`max_context` of the preview), by model key.
 * A row not named here has a file that says nothing, which the page reads as no ceiling (the scenario
 * documents all state none).
 */
export const MAX_CONTEXT: Readonly<Record<string, number>> = {
  'halo-e4b': 65_536,
};

const BYTES_PER_MIB = 1_048_576;

function isTable(value: unknown): value is Table {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The value at the dotted `path` of a nested table, as the catalog words it (`kv = "q8_0"` is `kv.k` and `kv.v`). */
export function profileValue(profile: Table, path: string): string | null {
  const [head, ...rest] = path.split('.');
  if (head === undefined) return null;
  const node = profile[head];
  if (rest.length === 0) return typeof node === 'string' || typeof node === 'number' ? String(node) : null;
  if (head === 'kv' && typeof node === 'string') return node;
  return isTable(node) ? profileValue(node, rest.join('.')) : null;
}

interface Declared {
  readonly name: string;
  readonly knob: string;
  readonly takes: string;
}

/** The knobs the Simple view reads, in the order the engines declare them. */
const SIMPLE: readonly Declared[] = [
  { name: 'kv.k', knob: 'kv', takes: 'any text' },
  { name: 'kv.v', knob: 'kv', takes: 'any text' },
  { name: 'speculative.mode', knob: 'speculative', takes: '`off`, `mtp`, `draft`, `ngram` or the backend’s own word' },
  { name: 'speculative.depth', knob: 'speculative', takes: 'a whole number' },
  { name: 'reasoning.mode', knob: 'reasoning', takes: '`auto`, `on`, `off` or the backend’s own word' },
  { name: 'reasoning.budget', knob: 'reasoning', takes: 'a count, `unlimited` or the backend’s own value' },
  { name: 'vision.projector', knob: 'vision', takes: '`auto` or `off`' },
  { name: 'placement.mode', knob: 'placement', takes: '`fit` or `manual`' },
];

/** What every engine of the fixture declares for the Simple view: one KV type, and no more. */
const OTHER_ENGINES: readonly Declared[] = [{ name: 'kv', knob: 'kv', takes: 'any text' }];

function declaredBy(row: ModelRow | undefined): readonly Declared[] {
  return row?.engine_family === 'llama-cpp' ? SIMPLE : OTHER_ENGINES;
}

function settingOf(declared: Declared, profile: Table): KnobState {
  const value = profileValue(profile, declared.name);
  return {
    name: declared.name,
    knob: declared.knob,
    fields: [declared.name],
    value,
    source: value === null ? null : 'row',
    takes: declared.takes,
    gate: { state: 'editable' },
  };
}

/** The knobs of the scenario's document that the Simple view does not own, with the memory the row states. */
function baseKnobs(document: ProfilePreview, context: number, declared: readonly Declared[], profile: Table): KnobState[] {
  const kept = document.knobs
    .filter((knob) => !declared.some((entry) => entry.name === knob.name))
    .map((knob) => (knob.name === 'context_per_slot' ? { ...knob, value: String(context), source: 'row' as const } : knob));
  return [...kept, ...declared.map((entry) => settingOf(entry, profile))];
}

function catalogRow(product: ProductSnapshot, key: string): { readonly fields: Table; readonly context: number } | null {
  const row = product.catalog.models.find((candidate) => candidate.key === key);
  return row === undefined ? null : { fields: row.fields, context: row.context };
}

/** The card the page is judged against: the scenario's, or the size `?gpu=` asks for. */
function cardOf(document: ProfilePreview, search: string): GpuFacts {
  const asked = Number(new URLSearchParams(search).get('gpu'));
  const gpu = document.gpu;
  if (!Number.isFinite(asked) || asked <= 0) return gpu;
  const total = Math.round(asked * MIB_PER_GIB);
  return { total_mib: total, free_mib: Math.min(gpu.free_mib ?? total, total), held_by_model_mib: gpu.held_by_model_mib };
}

function withValue(knobs: readonly KnobState[], edits: readonly KnobEdit[]): KnobState[] {
  const staged = new Map(edits.map((edit) => [edit.field, edit.value]));
  return knobs.map((knob) => {
    const value = staged.get(knob.name);
    return value === undefined ? knob : { ...knob, value, source: 'row' as const };
  });
}

/** The one-time argument diff of a typed edit of the cache precision, for a row that carries it as raw arguments. */
function liftOf(key: string, edits: readonly KnobEdit[]): { readonly lift: ArgvDiff | null; readonly identity: IdentityChange | null } {
  const raw = RAW_ARGS[key];
  const lifted = ['-ctk q8_0', '-ctv q8_0'];
  if (raw === undefined || !edits.some((edit) => edit.field === 'kv.k' || edit.field === 'kv.v')) return { lift: null, identity: null };
  const to = raw.filter((argument, index) => !['-ctk', '-ctv'].includes(argument) && !['-ctk', '-ctv'].includes(raw[index - 1] ?? ''));
  return {
    lift: { from: [...raw], to, lifted },
    identity: {
      profile_id: { from: 'profile-before', to: 'profile-after', changed: true },
      cache_id: { from: 'cache-before', to: 'cache-after', changed: true },
    },
  };
}

/**
 * The preview of `modelKey` with `edits` staged, over the scenario's document `document`: the
 * model's weights, the engine's knobs, what its catalog row has saved, and the card. `search` is the
 * page's query string (`?gpu=`).
 */
export function modelPreview(
  document: ProfilePreview,
  input: { readonly modelKey: string; readonly edits: readonly KnobEdit[]; readonly product: ProductSnapshot; readonly dashboard: Dashboard | null; readonly search: string; readonly reader?: StagedReader },
): ProfilePreview {
  const { modelKey, edits, product, dashboard, search, reader } = input;
  const row = dashboard?.models.models.find((candidate) => candidate.key === modelKey);
  const saved = catalogRow(product, modelKey);
  const profile = isTable(saved?.fields.profile) ? saved.fields.profile : {};
  const stated = Number(profileValue(profile, 'context_per_slot') ?? saved?.context ?? 0);
  const staged = Number(edits.find((edit) => edit.field === 'context_per_slot')?.value);
  const context = Number.isInteger(staged) && staged > 0 ? staged : stated > 0 ? stated : (document.estimate.kv_mib ?? 0) * TOKENS_PER_KV_MIB;
  const fits = edits.some((edit) => edit.field === 'placement.mode' && edit.value === 'fit') || profileValue(profile, 'placement.mode') === 'fit';
  const bytes = row?.artifact_bytes ?? null;
  const placed = row !== undefined && !row.offloads_weights && !fits && bytes !== null && bytes > 0;
  const weights = placed ? Math.floor(bytes / BYTES_PER_MIB) : null;
  // The cache of the type the launch caches at, over the type the row has: the ratio of the ggml
  // blocks, the table `launch::kv_precision` reads. A word the table does not name leaves the cache
  // unknown, which is never counted as f16.
  const stagedType = (name: string): string | null => edits.find((edit) => edit.field === name)?.value ?? null;
  const ratio = cacheRatio(
    stagedType('kv.k') ?? stagedType('kv.v') ?? stagedType('kv'),
    profileValue(profile, 'kv.k') ?? profileValue(profile, 'kv.v') ?? profileValue(profile, 'kv'),
  );
  const kv = ratio === null ? null : Math.floor((context / TOKENS_PER_KV_MIB) * ratio);
  // The picture reader staged on the page: its file's bytes are on the card, or not at all; "on" with no size says nothing.
  // Edge0's reader is a helper program on the processor: nothing of it is on the card, whatever its file weighs.
  const projector = reader?.on !== true || row?.backend_kind === 'edge0' ? 0 : reader.bytes === undefined ? null : Math.round(reader.bytes / BYTES_PER_MIB);
  const total = weights === null || kv === null || projector === null ? null : weights + ENGINE_ALLOWANCE_MIB + kv + projector;
  const gpu = cardOf(document, search);
  const { lift, identity } = liftOf(modelKey, edits);
  return {
    ...document,
    model: modelKey,
    engine: row?.engine_family ?? document.engine,
    estimate: { weights_mib: weights, kv_mib: kv, projector_mib: projector, engine_mib: weights === null ? 0 : ENGINE_ALLOWANCE_MIB, other_mib: 0, total_mib: total },
    gpu,
    verdict: verdictOf(total, gpu, fits),
    knobs: withValue(baseKnobs(document, context, declaredBy(row), profile), edits.filter((edit) => edit.field !== 'context_per_slot')),
    lift_required: lift,
    identity_change: identity,
    max_context: MAX_CONTEXT[modelKey] === undefined ? document.max_context : { tokens: MAX_CONTEXT[modelKey], widened_by_rope_scaling: false },
    warnings: [],
  };
}

/** The lookup names of an `alias` field: comma separated, trimmed, the empty ones dropped. */
function aliasList(alias: string): string[] {
  return alias
    .split(',')
    .map((name) => name.trim())
    .filter((name) => name !== '');
}

/**
 * The sentence the daemon refuses a catalog with when two rows claim a name (`ConfigError::IdentityCollision`):
 * the name, the row that came first and the row that came second.
 */
function collisionWords(name: string, previous: string, key: string): string {
  return `model name collision \`${name}\` between \`${previous}\` and \`${key}\`; a key, an alias and a role name name one model, and a served model id of one row is the name a family shares (R-M3-59)`;
}

/**
 * The refusal of an `alias` that another row already claims, as the catalog's validator words it, or
 * `null`. A fixture row that states no alias has its key for one, as a row registered through the
 * product does.
 */
function aliasRefusal(product: ProductSnapshot, key: string, change: Table): string | null {
  if (typeof change.alias !== 'string') return null;
  const rows = product.catalog.models;
  const mine = rows.findIndex((row) => row.key === key);
  for (const name of aliasList(change.alias)) {
    for (const [index, other] of rows.entries()) {
      if (index === mine) continue;
      const aliases = typeof other.fields.alias === 'string' ? aliasList(other.fields.alias) : [other.key];
      const served = typeof other.fields.served_model_id === 'string' ? other.fields.served_model_id.trim() : '';
      if (other.key === name || aliases.includes(name) || served === name) {
        return index < mine ? collisionWords(name, other.key, key) : collisionWords(name, key, other.key);
      }
    }
  }
  return null;
}

/** `fields` merged into the row of `key`, the way `catalog::edit_model` merges them: a key replaces the key. */
export function editModelEffect(
  product: ProductSnapshot,
  action: Extract<ProductAction, { action: 'edit_model' }>,
): { readonly product: ProductSnapshot; readonly error: string | null } {
  const found = product.catalog.models.some((row) => row.key === action.key);
  if (!found) return { product, error: `Model \`${action.key}\` is not in the catalog.` };
  const change = isTable(action.fields) ? action.fields : {};
  const refused = aliasRefusal(product, action.key, change);
  if (refused !== null) return { product, error: refused };
  const models = product.catalog.models.map((row) => {
    if (row.key !== action.key) return row;
    const context = typeof change.context === 'number' ? change.context : row.context;
    // The summary's name is the row's `display_name`, the key when that is blank.
    const named = typeof change.display_name === 'string' ? change.display_name.trim() : '';
    const display_name = typeof change.display_name === 'string' ? (named === '' ? row.key : named) : row.display_name;
    // A saved `file` is a file the person chose: it is on this PC, which is all an unarchive asks of
    // an archived card (`archiving.rs`), so the fixture marks the artifact present.
    const chosen = typeof change.file === 'string' ? change.file.trim() : '';
    return {
      ...row,
      context,
      display_name,
      ...(chosen === '' ? { fields: { ...row.fields, ...change } } : { artifact: chosen, fields: { ...row.fields, ...change, artifact_present: true } }),
    };
  });
  return { product: { ...product, catalog: { ...product.catalog, models } }, error: null };
}

/** The dashboard after a saved edit that renamed the row or changed its names for apps: its row in the model list says so. */
export function renamedDashboard(dashboard: Dashboard, action: Extract<ProductAction, { action: 'edit_model' }>): Dashboard {
  const change = isTable(action.fields) ? action.fields : {};
  const name = typeof change.display_name === 'string' ? change.display_name.trim() : null;
  const alias = typeof change.alias === 'string' ? change.alias : null;
  if (name === null && alias === null) return dashboard;
  const models = dashboard.models.models.map((row) =>
    row.key === action.key ? { ...row, display_name: name === null ? row.display_name : name === '' ? row.key : name, alias: alias ?? row.alias } : row,
  );
  return { ...dashboard, models: { ...dashboard.models, models } };
}

/**
 * The dashboard of a restarted launch: its server runs what the catalog row says now, so the
 * memory its slots report is the row's. Anything else of the dashboard stays as it was.
 */
export function restartedDashboard(dashboard: Dashboard, product: ProductSnapshot): Dashboard {
  const key = dashboard.status.model;
  const saved = key === null ? null : catalogRow(product, key);
  const profile = isTable(saved?.fields.profile) ? saved.fields.profile : {};
  const perSlot = Number(profileValue(profile, 'context_per_slot') ?? saved?.context ?? 0);
  if (saved === null || !(perSlot > 0) || dashboard.runtime === null) return dashboard;
  const params = { ...dashboard.runtime.primary.launch_params, context: String(perSlot) };
  return {
    ...dashboard,
    runtime: {
      ...dashboard.runtime,
      primary: { ...dashboard.runtime.primary, launch_params: params },
      slots: dashboard.runtime.slots.map((slot) => ({ ...slot, n_ctx: perSlot })),
    },
  };
}

/** The `fields` of an edit as JSON, for a test that writes one. */
export type EditFields = JsonValue;

/**
 * `set_model_engine` on the fixture product, refusing what the product service refuses, in the
 * service's words (`src/product/service/set_engine.rs`): an unknown runtime, a runtime whose
 * program this PC has lost (the engine facts' `program_missing`), an unknown row, and a kind that
 * cannot read the row's file (the support matrix's `model_formats`). A user catalog that redefines
 * a row cannot exist in the fixture's single-layer product, so that refusal has no fixture case.
 * The accepted effect writes the row's engine, nothing else: its `backend` kind, its `runtime_id`,
 * and the two keys the catalog names.
 */
export function setEngineEffect(
  product: ProductSnapshot,
  action: Extract<ProductAction, { action: 'set_model_engine' }>,
): { readonly product: ProductSnapshot; readonly backend: string | null; readonly error: string | null } {
  const runtime = product.runtimes.find((candidate) => candidate.id === action.runtime);
  if (runtime === undefined) {
    return { product, backend: null, error: `runtime \`${action.runtime}\` is not registered` };
  }
  if (isProgramMissing(runtime.id)) {
    return { product, backend: null, error: `runtime executable ${runtime.program} does not exist` };
  }
  const row = product.catalog.models.find((candidate) => candidate.key === action.key);
  if (row === undefined) {
    return { product, backend: null, error: `model \`${action.key}\` is not registered` };
  }
  if (runtime.backend !== row.backend) {
    const format = modelFormatCode(row.artifact, row.backend);
    const reads = product.support.find((candidate) => candidate.backend === runtime.backend)?.model_formats.includes(format) ?? false;
    if (!reads) {
      return {
        product,
        backend: null,
        error: `runtime \`${runtime.id}\` runs ${runtime.backend}, which cannot read this model's ${format} file`,
      };
    }
  }
  const models = product.catalog.models.map((candidate) =>
    candidate.key === action.key
      ? {
          ...candidate,
          backend: runtime.backend,
          runtime_id: runtime.id,
          fields: { ...candidate.fields, backend_kind: runtime.backend, backend_runtime: runtime.id },
        }
      : candidate,
  );
  return { product: { ...product, catalog: { ...product.catalog, models } }, backend: runtime.backend, error: null };
}

/**
 * The model list after a saved engine switch: the row says what it runs on now, as a daemon that
 * reloaded the catalog would report it. The other rows stay as they were.
 */
export function engineMovedDashboard(dashboard: Dashboard, key: string, runtime: RuntimeRegistration): Dashboard {
  const models = dashboard.models.models.map((row) =>
    row.key === key
      ? {
          ...row,
          backend: kindLabel(runtime.backend),
          backend_kind: runtime.backend,
          engine_family: runtime.backend,
          backend_runtime: runtime.id,
          backend_program: runtime.program,
        }
      : row,
  );
  return { ...dashboard, models: { ...dashboard.models, models } };
}
