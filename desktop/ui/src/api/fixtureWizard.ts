// What the fixture does for the setup wizard: the answer of the scan for installs the machine
// already holds, the recipes of `fixtureRecipes.ts`, and the one action the wizard plays that no
// other screen does, `register_model` (a model file added in place: the catalog gets a row, the
// served list gets the row the daemon would serve for it). FIXTURE-ONLY: nothing here is in the
// production bundle. It computes no estimate of its own; the preview of a registered row is the
// scenario's preview document moved by `fixtureModelDetail.ts`, with the card empty (a wizard
// model has never run).
//
// Two switches of the address, read by `setupOptions`: `?setup=off` is a daemon that has neither
// the scan nor the recipes (the wizard then says what it cannot tell), `?found=none` is a machine
// with nothing to adopt.
import { TOKENS_PER_KV_MIB, ENGINE_ALLOWANCE_MIB } from './preview';
import type { ProfilePreview } from './preview';
import { FIXTURE_RECIPES, fixtureFit } from './fixtureRecipes';
import type { RecipesApi } from './recipes';
import { ModelRowSchema } from './schemas';
import { FoundInstallSchema, type FoundInstall, type SetupApi } from './setup';
import type { Dashboard, DownloadAdd, JobSnapshot, ModelDraft, ModelRow, ProductAction, ProductSnapshot } from './types';
import { BYTES_PER_GIB } from '../lib/size';

export interface SetupOptions {
  /** The daemon has the scan and the recipes. */
  readonly slices: boolean;
  /** The machine has something to adopt. */
  readonly found: boolean;
  /** The scan also finds a Strata server program (`?found=strata`): what the engine step prefills. */
  readonly strata: boolean;
  /**
   * The recipes list the fixture's invented suggestions. `false` (`?recipes=shipped`, and the
   * `windows` scenario, the installed app's PC) lists what the shipped library answers: its recipes
   * are examples, so none is for this PC.
   */
  readonly recipes: boolean;
}

/** The options an address asks for; anything else is the default (everything on). */
export function setupOptions(search: string): SetupOptions {
  const query = new URLSearchParams(search);
  return {
    slices: query.get('setup') !== 'off',
    found: query.get('found') !== 'none',
    strata: query.get('found') === 'strata',
    recipes: query.get('recipes') !== 'shipped' && query.get('scenario') !== 'windows',
  };
}

const BYTES_PER_MIB = 1024 ** 2;
/** What the fixture says a file is when the wizard registers one: a mid-sized quantised model. */
const REGISTERED_BYTES = Math.round(9.8 * BYTES_PER_GIB);
/** Memory other programs hold on the card of the wizard's preview, in MiB: a desktop and a browser. */
const OTHER_ON_CARD_MIB = 1536;

/** The findings of a machine that has LM Studio, a hub cache and a `llama-server` on `PATH`, in the scan's own order. */
const FOUND: readonly FoundInstall[] = [
  FoundInstallSchema.parse({
    kind: 'huggingface-cache',
    path: '~/.cache/huggingface/hub/models--acme-labs--halo-e4b-it-GGUF',
    engine_hint: 'llama-cpp',
    model_count: 1,
    bytes: 4_402_341_478,
  }),
  FoundInstallSchema.parse({ kind: 'llama-server-path', path: '/usr/local/bin/llama-server', engine_hint: 'llama-cpp', model_count: 0, bytes: 0 }),
  FoundInstallSchema.parse({
    kind: 'lm-studio-models',
    path: '~/.lmstudio/models',
    engine_hint: 'llama-cpp',
    model_count: 4,
    bytes: 51_539_607_552,
  }),
];

/**
 * A Strata server program, as a scan that knows other engines' programs would report it: the wizard
 * reads the engine of a program from `engine_hint`. The product's own scan finds `llama-server` only.
 */
const FOUND_STRATA = FoundInstallSchema.parse({
  kind: 'llama-server-path',
  path: '/opt/strata/bin/strata-server',
  engine_hint: 'strata',
  model_count: 0,
  bytes: 0,
});

/** The scan of the fixture machine; `found: false` is a machine with nothing on it. */
export function setupSlice(options: SetupOptions): SetupApi | undefined {
  if (!options.slices) return undefined;
  const found = options.strata ? [...FOUND, FOUND_STRATA] : [...FOUND];
  return { scan: () => Promise.resolve(options.found ? found : []) };
}

/** The recipes of the fixture, as the loader would list them and `Recipe::auto_fit` would fit them. */
export function recipesSlice(options: SetupOptions): RecipesApi | undefined {
  if (!options.slices) return undefined;
  return {
    list: () => Promise.resolve(options.recipes ? [...FIXTURE_RECIPES] : []),
    fit: (id) => Promise.resolve(fixtureFit(id)),
  };
}

// --- registering a model ---------------------------------------------------------------------------

/** The row of the served list for a file the wizard registered. */
function rowOf(draft: ModelDraft): ModelRow {
  const context = draft.context;
  const vram = Math.round(REGISTERED_BYTES / BYTES_PER_MIB) + ENGINE_ALLOWANCE_MIB + Math.floor(context / TOKENS_PER_KV_MIB);
  return ModelRowSchema.parse({
    key: draft.key,
    display_name: draft.display_name,
    file: draft.artifact,
    model_ref: draft.model_ref,
    alias: draft.key,
    purpose: 'general',
    context,
    quant: 'Q4_K_M',
    kv: '',
    backend: draft.backend,
    backend_kind: draft.backend,
    backend_runtime: draft.backend,
    engine_family: draft.backend,
    hint: 'A file added in place by the setup.',
    routing_status: 'manual',
    architecture: 'dense',
    speed_tier: 'balanced',
    availability: 'available',
    available: true,
    artifact_available: true,
    backend_executable: true,
    local_path: draft.artifact,
    artifact_bytes: REGISTERED_BYTES,
    vram_estimate_mib: vram,
  });
}

/** The served list with the rows the wizard registered that it does not hold yet. */
export function withAdded(dashboard: Dashboard, added: readonly ModelRow[]): Dashboard {
  const missing = added.filter((row) => !dashboard.models.models.some((candidate) => candidate.key === row.key));
  if (missing.length === 0) return dashboard;
  return { ...dashboard, models: { ...dashboard.models, models: [...dashboard.models.models, ...missing] } };
}

/**
 * The preview document of a row the wizard registered: the scenario's own, moved to a card that
 * has nothing loaded on it (the model never ran) and other programs holding what a desktop holds.
 */
export function unloadedPreview(document: ProfilePreview): ProfilePreview {
  const total = document.gpu.total_mib ?? 0;
  return { ...document, gpu: { total_mib: total, free_mib: Math.max(0, total - OTHER_ON_CARD_MIB), held_by_model_mib: 0 } };
}

/** What the fixture lends the actions below: the state they change and the jobs they report. */
export interface WizardHost {
  product(): ProductSnapshot;
  setProduct(next: ProductSnapshot): void;
  /** The rows registered so far. */
  added(): readonly ModelRow[];
  addRow(row: ModelRow): void;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
  /** The scripted refusal of the next mutation, once, with the job's `result`; `null` when there is none. */
  refusal(): { readonly words: string; readonly result: unknown } | null;
}

function registerModel(host: WizardHost, draft: ModelDraft): string {
  const label = `Register ${draft.key}`;
  const refused = host.refusal();
  if (refused !== null) return host.newJob(label, 'failed', { error: refused.words, result: refused.result }).id;
  const product = host.product();
  if (draft.artifact.endsWith('/missing.gguf')) {
    return host.newJob(label, 'failed', { error: `model file ${draft.artifact} does not exist` }).id;
  }
  if (product.catalog.models.some((row) => row.key === draft.key)) {
    return host.newJob(label, 'failed', { error: `model \`${draft.key}\` is already in the catalog` }).id;
  }
  appendRow(host, draft);
  return host.newJob(label, 'succeeded', { result: { model: draft.key } }).id;
}

/** The catalog gets a row for `draft`, and the served list the row the daemon would serve for it. */
function appendRow(host: WizardHost, draft: ModelDraft): void {
  const product = host.product();
  const entry = {
    key: draft.key,
    display_name: draft.display_name,
    backend: draft.backend,
    runtime_id: draft.runtime_id,
    artifact: draft.artifact,
    model_ref: draft.model_ref,
    context: draft.context,
    available: true,
    // the file arrived now: the newest-first list puts this row at its top
    artifact_modified_ms: Date.now(),
    file_fault: null,
    fault_detail: null,
    vision: null,
    files: [],
    fields: {},
  };
  host.setProduct({
    ...product,
    catalog: { ...product.catalog, configured: true, models: [...product.catalog.models, entry] },
    catalog_state: { state: 'present' },
  });
  host.addRow(rowOf(draft));
}

/**
 * What the library does at the end of a download that carries `add` (`register.rs`): the row is
 * written for the file where it is, the key is numbered if a row has it by now (no row is ever
 * replaced), and the answer is the key and the name the job's result states.
 */
export function addDownloaded(host: WizardHost, add: DownloadAdd, repo: string, path: string): { readonly key: string; readonly name: string } {
  const taken = new Set(host.product().catalog.models.map((row) => row.key));
  let key = add.key;
  for (let number = 2; taken.has(key); number += 1) key = `${add.key}-${String(number)}`;
  appendRow(host, {
    key,
    display_name: add.display_name,
    backend: add.backend,
    runtime_id: add.runtime_id,
    artifact: path,
    model_ref: repo,
    context: add.context,
    fields: add.fields ?? {},
  });
  return { key, name: add.display_name };
}

/** Plays the actions of the wizard that no other screen needs; `null` for any other action. */
export function playWizardAction(host: WizardHost, action: ProductAction): string | null {
  return action.action === 'register_model' || action.action === 'register_backend_model' ? registerModel(host, action.draft) : null;
}
