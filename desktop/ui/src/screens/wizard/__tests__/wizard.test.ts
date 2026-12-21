import { describe, expect, it } from 'vitest';

import type { Dashboard, ModelRow, ProductSnapshot } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import type { ScenarioName } from '../../../api/fixtureOptions';
import { FIXTURE_RECIPES, fixtureFit } from '../../../api/fixtureRecipes';
import { setupOptions, setupSlice, recipesSlice, withAdded } from '../../../api/fixtureWizard';
import { withPlatform } from '../../../api/fixtureEngines';
import { FoundInstallSchema } from '../../../api/setup';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { suggestionVerdict, provenanceLine } from '../cards';
import { MAX_CARDS, entriesFor, entriesOf, firstChoice, leftOut, recipeVerdict, rowOfRecipe } from '../choices';
import { LLAMA, installedOf } from '../engines';
import { adoptableProgram, holdsModels, modelsFound, rowsOf } from '../found';
import { percentOf, phasesOf } from '../load';
import { pcFactsOf, wslOf } from '../pc';
import type { EngineFacts } from '../../../api/engines';
import { OPTIONAL_STEPS, STEPS, factsOf, fallbackModel, resumeStep, stepAfter, stepBefore } from '../steps';

async function scene(name: ScenarioName, platform: 'linux' | 'windows' = 'linux') {
  const scenario = await loadScenario(name);
  const product: ProductSnapshot = withPlatform(scenario.product, platform);
  return { product, dashboard: scenario.dashboard, connection: scenario.connection };
}

function row(change: Partial<ModelRow>): ModelRow {
  const base = { key: 'x', display_name: 'X', file: 'x/x.gguf', model_ref: null, local_path: null, available: true, availability: 'available' };
  return { ...base, ...change } as unknown as ModelRow;
}

describe('a_finished_engine_step_is_skipped_on_resume', () => {
  it('starts at the first step that is not done, read from what the snapshots say', () => {
    expect(resumeStep({ engine: false, model: false, pairs: false, setupJob: null, live: 'none' })).toBe('check');
    expect(resumeStep({ engine: true, model: false, pairs: false, setupJob: null, live: 'none' })).toBe('model');
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: null, live: 'stopped' })).toBe('memory');
    // Only a setup job is a setup: a load beside none is a client's switch, said at the end.
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: null, live: 'loading' })).toBe('done');
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: null, live: 'restoring' })).toBe('done');
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: null, live: 'failed' })).toBe('memory');
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: 'active', live: 'loading' })).toBe('load');
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: 'failed', live: 'failed' })).toBe('load');
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: null, live: 'ready' })).toBe('done');
    expect(resumeStep({ engine: true, model: true, pairs: false, setupJob: null, live: 'sleeping' })).toBe('done');
  });

  it('reads the same from the scenario files: an empty machine starts over, a running one is done', async () => {
    const where = async (name: ScenarioName) => resumeStep(factsOf(await scene(name)));
    expect(await where('empty')).toBe('check');
    expect(await where('ready')).toBe('done');
    expect(await where('loading')).toBe('done');
    expect(await where('failed')).toBe('memory');
    expect(await where('stopped-by-user')).toBe('memory');
  });

  it('skips the engine when one is registered and the model when one is on the PC, without a stored cursor', async () => {
    const empty = await scene('empty');
    const runtime = (await scene('ready')).product.runtimes[0];
    if (runtime === undefined) throw new Error('the ready scenario has an engine');
    // the engine is in a catalog that is there: a runtime beside a catalog that is not is no engine (`steps.ts`)
    const withEngine: ProductSnapshot = { ...empty.product, runtimes: [runtime], catalog_state: { state: 'present' } };
    expect(resumeStep(factsOf({ ...empty, product: withEngine }))).toBe('model');
  });

  it('starts at the recommendation when there is an engine, no model and a pair to recommend', () => {
    // The pairs are the library's list for this PC: with a top pair for either purpose the setup finishes there; without, at the model.
    expect(resumeStep({ engine: true, model: false, pairs: true, setupJob: null, live: 'none' })).toBe('recommend');
    expect(resumeStep({ engine: true, model: false, pairs: false, setupJob: null, live: 'none' })).toBe('model');
    // A recommendation opens first even before an engine is there (the PC is one line above it); without one the PC check opens.
    expect(resumeStep({ engine: false, model: false, pairs: true, setupJob: null, live: 'none' })).toBe('recommend');
    expect(resumeStep({ engine: false, model: false, pairs: false, setupJob: null, live: 'none' })).toBe('check');
    // A machine with a model is placed by what the daemon does with it: the pairs do not matter.
    expect(resumeStep({ engine: true, model: true, pairs: true, setupJob: null, live: 'stopped' })).toBe('memory');
    expect(resumeStep({ engine: true, model: true, pairs: true, setupJob: null, live: 'ready' })).toBe('done');
  });

  it('starts at the recommendation while a setup runs or after it failed, even on a first run with no engine yet', () => {
    // The chain installs the engine, so on a first run there is none yet; it is the recommendation that shows the progress.
    expect(resumeStep({ engine: false, model: false, pairs: false, setupJob: 'active', live: 'none' })).toBe('recommend');
    expect(resumeStep({ engine: true, model: false, pairs: false, setupJob: 'active', live: 'none' })).toBe('recommend');
    expect(resumeStep({ engine: true, model: false, pairs: false, setupJob: 'failed', live: 'none' })).toBe('recommend');
    // A model that is there is placed by what the daemon does with it, whatever the setup says.
    expect(resumeStep({ engine: true, model: true, pairs: true, setupJob: 'active', live: 'loading' })).toBe('load');
    expect(resumeStep({ engine: true, model: true, pairs: true, setupJob: 'failed', live: 'stopped' })).toBe('memory');
    expect(resumeStep({ engine: true, model: true, pairs: true, setupJob: 'active', live: 'ready' })).toBe('done');
  });

  it('reads the setup fact from the jobs of the product snapshot', async () => {
    const empty = await scene('empty');
    const driver = { id: 'd', label: 'Set up', stage: 'downloading', status: 'running', progress: null, downloaded_bytes: 0, total_bytes: null, message: '', log_path: '', error: null, result: null, setup: { pair: 'a', label: 'A', now: 'model', engine: { state: 'done' }, model: { state: 'running' }, start: { state: 'waiting' }, model_key: null, engine_version: null } } as unknown as ProductSnapshot['jobs'][number];
    expect(factsOf({ ...empty, product: { ...empty.product, jobs: [driver] } }).setupJob).toBe('active');
    expect(factsOf({ ...empty, product: { ...empty.product, jobs: [{ ...driver, status: 'failed' }] } }).setupJob).toBe('failed');
    expect(factsOf(empty).setupJob).toBeNull();
    expect(resumeStep(factsOf({ ...empty, product: { ...empty.product, jobs: [driver] } }))).toBe('recommend');
  });

  it('names the three steps only the by-hand way visits', () => {
    expect(OPTIONAL_STEPS).toEqual(['engine', 'model', 'memory']);
  });

  it('walks the seven steps in order and stops at the ends', () => {
    expect(STEPS).toEqual(['check', 'recommend', 'engine', 'model', 'memory', 'load', 'done']);
    expect(stepBefore('check')).toBeNull();
    expect(stepAfter('check')).toBe('recommend');
    expect(stepAfter('recommend')).toBe('engine');
    expect(stepBefore('engine')).toBe('recommend');
    expect(stepBefore('recommend')).toBe('check');
    expect(stepAfter('load')).toBe('done');
    expect(stepAfter('done')).toBeNull();
  });

  it('names the model the app works with when the person has not chosen one in this window', async () => {
    expect(fallbackModel(await scene('ready'))).toBe('strata-swift-1-5-iq3-s');
    expect(fallbackModel(await scene('empty'))).toBeNull();
  });
});

describe('the registered build of an engine', () => {
  it('finds the registered build of an engine', async () => {
    const { product } = await scene('ready');
    expect(installedOf(product, LLAMA)?.backend).toBe('llama-cpp');
    expect(installedOf((await scene('empty')).product, LLAMA)).toBeNull();
  });
});

describe('what the first step says of the PC', () => {
  it('reads the card, the driver and the memory', async () => {
    const linux = pcFactsOf((await scene('empty', 'linux')).product.hardware);
    expect(linux.gpu).toEqual({ name: 'NVIDIA GeForce RTX 5090', gb: 32 });
    expect(linux.driver).toBe('621.14');
    expect(linux.ramGb).toBeCloseTo(92, 0);
  });

  it('says WSL2 only where an engine’s guided setup needs it, as that setup detected it', () => {
    const guided = (done: boolean): EngineFacts['backends'][number] => ({
      backend: 'vllm',
      pinned_version: null,
      newer_source: false,
      runs_on: ['WSL2'],
      guided: { steps: [{ id: 'wsl', done, found: done ? 'WSL 2.6 with Ubuntu 24.04' : null }, { id: 'install', done: false, found: null }], command: null, version: null },
    });
    const facts = (backends: EngineFacts['backends']): EngineFacts => ({ offers_enabled: false, offers_available: false, builds: [], backends, feed: { checking: false, checked_ms: null, retry_at_ms: null, refused: null }, configuration_error: null });
    // No facts, or no engine with the step (vLLM installs natively): no row, never a false "Not set up".
    expect(wslOf(null)).toBeNull();
    expect(wslOf(facts([{ ...guided(false), guided: null }]))).toBeNull();
    expect(wslOf(facts([guided(false)]))).toEqual({ done: false, found: null, backends: ['vllm'] });
    expect(wslOf(facts([guided(true)]))).toEqual({ done: true, found: 'WSL 2.6 with Ubuntu 24.04', backends: ['vllm'] });
    // VLLM installed natively and answering, and the row still said "Nur für vLLM nötig".
    expect(wslOf(facts([guided(false)]), new Set(['vllm']))).toBeNull();
    // A fresh Windows PC: vLLM not installed yet, but it installs natively ("CUDA 13.2"), and the
    // first step still said "WSL2 · Nicht eingerichtet. Nur für vLLM nötig." (2026-11-14).
    expect(wslOf(facts([{ ...guided(false), runs_on: ['CUDA 13.2'] }]))).toBeNull();
  });

  it('says a machine without a card has none', async () => {
    const { product } = await scene('empty');
    const bare = pcFactsOf({ ...product.hardware, gpu: [] });
    expect(bare.gpu).toBeNull();
    expect(bare.driver).toBeNull();
  });
});

describe('what the scan found', () => {
  const FOUND = [
    FoundInstallSchema.parse({ kind: 'huggingface-cache', path: '~/cache/models--a--b', engine_hint: 'llama-cpp', model_count: 1, bytes: 10 }),
    FoundInstallSchema.parse({ kind: 'huggingface-cache', path: '~/cache/models--a--c', engine_hint: 'llama-cpp', model_count: 2, bytes: 20 }),
    FoundInstallSchema.parse({ kind: 'llama-server-path', path: '/usr/bin/llama-server', engine_hint: 'llama-cpp', model_count: 0, bytes: 0 }),
    FoundInstallSchema.parse({ kind: 'surprise', path: '/x', model_count: 9, bytes: 9 }),
  ];

  it('makes one row per kind and sums what is in them, and drops a kind it does not know', () => {
    expect(rowsOf(FOUND)).toEqual([
      { kind: 'huggingface-cache', places: 2, models: 3, bytes: 30 },
      { kind: 'llama-server-path', places: 1, models: 0, bytes: 0 },
    ]);
    expect(modelsFound(FOUND)).toBe(3);
    expect(holdsModels('lm-studio-models')).toBe(true);
    expect(holdsModels('llama-server-path')).toBe(false);
  });

  it('offers a program that stands as a file, and no runtime folder of another app', () => {
    expect(adoptableProgram(FOUND)?.path).toBe('/usr/bin/llama-server');
    expect(adoptableProgram([FoundInstallSchema.parse({ kind: 'lm-studio-runtime', path: '~/lm/backend', model_count: 0, bytes: 0 })])).toBeNull();
  });

  it('is what the fixture machine answers, in the scan\'s own order, and nothing with ?found=none', async () => {
    const slice = setupSlice(setupOptions(''));
    expect((await slice?.scan())?.map((install) => install.kind)).toEqual(['huggingface-cache', 'llama-server-path', 'lm-studio-models']);
    expect(await setupSlice(setupOptions('?found=none'))?.scan()).toEqual([]);
    expect(setupSlice(setupOptions('?setup=off'))).toBeUndefined();
    expect(recipesSlice(setupOptions('?setup=off'))).toBeUndefined();
  });
});

describe('the cards of the model step', () => {
  it('draws the six suggestions of the fixture, the first measured one that fits as written recommended', () => {
    const fits = Object.fromEntries(FIXTURE_RECIPES.map((recipe) => [recipe.id, fixtureFit(recipe.id)]));
    const entries = entriesOf(FIXTURE_RECIPES, fits, []);
    expect(entries).toHaveLength(MAX_CARDS);
    expect(entries.filter((entry) => entry.recommended).map((entry) => entry.id)).toEqual(['aster-35b-a3b-balanced']);
    expect(entries.every((entry) => entry.row === null)).toBe(true);
    expect(firstChoice(entries)).toBeNull();
  });

  it('recommends none when no suggestion is measured and fits as written', () => {
    const fits = { 'halo-e4b-small': fixtureFit('halo-e4b-small') };
    const only = FIXTURE_RECIPES.filter((recipe) => recipe.id === 'halo-e4b-small');
    expect(entriesOf(only, fits, []).some((entry) => entry.recommended)).toBe(false);
  });

  it('puts what is on this PC first and takes it as the first choice', async () => {
    const { dashboard } = await scene('ready');
    const rows = dashboard?.models.models ?? [];
    const fits = Object.fromEntries(FIXTURE_RECIPES.map((recipe) => [recipe.id, fixtureFit(recipe.id)]));
    const entries = entriesOf(FIXTURE_RECIPES, fits, rows);
    expect(entries).toHaveLength(MAX_CARDS);
    // The Aster suggestion is the row the catalog has: one card, here, and the recommended one.
    expect(entries[0]).toMatchObject({ id: 'aster-35b-a3b-balanced', recommended: true });
    expect(entries[0]?.row?.key).toBe('aster-35b-a3b');
    // Six models are here (two of them no suggestion names, Swift is one): they fill the cards.
    expect(entries.slice(0, 6).every((entry) => entry.row !== null)).toBe(true);
    expect(entries.map((entry) => entry.row?.key ?? null).slice(0, 6)).toContain('ember-flash');
    expect(entries[5]?.row?.key).toBe('strata-swift-1-5-iq3-s');
    expect(firstChoice(entries)).toBe('aster-35b-a3b');
    expect(leftOut(entries, rows)).toBe(0);
  });

  it('lists only what the engine chosen on the engine step runs (WIN-254)', async () => {
    const { dashboard } = await scene('ready');
    const rows = dashboard?.models.models ?? [];
    const fits = Object.fromEntries(FIXTURE_RECIPES.map((recipe) => [recipe.id, fixtureFit(recipe.id)]));
    const strata = entriesFor(FIXTURE_RECIPES, fits, rows, 'strata');
    expect(strata.length).toBeGreaterThan(0);
    expect(strata.every((entry) => (entry.row?.backend_kind ?? entry.recipe?.backend) === 'strata')).toBe(true);
    expect(entriesFor(FIXTURE_RECIPES, fits, rows, 'ninfer')).toEqual([]);
    expect(entriesFor(FIXTURE_RECIPES, fits, rows, null)).toEqual(entriesOf(FIXTURE_RECIPES, fits, rows));
  });

  it('counts the models on this PC that the six cards leave out', () => {
    const many = Array.from({ length: 9 }, (_, index) => row({ key: `m${String(index)}`, display_name: `M${String(index)}` }));
    const entries = entriesOf([], {}, many);
    expect(entries).toHaveLength(MAX_CARDS);
    expect(leftOut(entries, many)).toBe(3);
  });

  it('matches a suggestion to a row by repository or by file name, and ignores a row that is not here', () => {
    const [recipe] = FIXTURE_RECIPES;
    if (recipe === undefined) throw new Error('the fixture has recipes');
    expect(rowOfRecipe(recipe, [row({ key: 'a', model_ref: recipe.model })])?.key).toBe('a');
    expect(rowOfRecipe(recipe, [row({ key: 'b', file: `some/dir/${recipe.file.toUpperCase()}` })])?.key).toBe('b');
    expect(rowOfRecipe(recipe, [row({ key: 'c', model_ref: recipe.model, available: false })])).toBeNull();
  });

  it('reads a fit as fits, lowered, system memory, needs a build, or not worked out', () => {
    const kind = (id: string) => {
      const recipe = FIXTURE_RECIPES.find((candidate) => candidate.id === id);
      if (recipe === undefined) throw new Error(id);
      return recipeVerdict(recipe, fixtureFit(id)).kind;
    };
    expect(kind('aster-35b-a3b-balanced')).toBe('fits');
    expect(kind('borealis-27b-chat')).toBe('lowered');
    expect(kind('dune-scout-17b')).toBe('system');
    expect(kind('fjord-120b')).toBe('needs-build');
    const [first] = FIXTURE_RECIPES;
    if (first === undefined) throw new Error('the fixture has recipes');
    expect(recipeVerdict(first, null).kind).toBe('unknown');
    expect(recipeVerdict(first, fixtureFit('nothing')).kind).toBe('unknown');
  });

  it('says it in both languages, and says a measurement is a measurement', () => {
    const borealis = FIXTURE_RECIPES.find((recipe) => recipe.id === 'borealis-27b-chat');
    const halo = FIXTURE_RECIPES.find((recipe) => recipe.id === 'halo-e4b-small');
    if (borealis === undefined || halo === undefined) throw new Error('the fixture has them');
    const en = createI18n('en');
    const de = createI18n('de');
    expect(suggestionVerdict(borealis, fixtureFit(borealis.id), en).label).toBe('Fits with 64K of memory');
    expect(suggestionVerdict(borealis, fixtureFit(borealis.id), de).label).toBe('Passt mit 64K Gedächtnis');
    expect(provenanceLine(borealis, en)).toContain('Measured, not guaranteed');
    expect(provenanceLine(halo, de)).toContain('nicht gemessen');
    expect(borealis.measurement.guaranteed).toBe(false);
  });
});

describe('what the loading step says', () => {
  async function phases(name: ScenarioName, key: string) {
    const { product, dashboard, connection } = await scene(name);
    const live = liveStateOf({ connection, dashboard, product });
    const rowOfKey = dashboard?.models.models.find((candidate) => candidate.key === key) ?? null;
    return phasesOf({ product, dashboard, row: rowOfKey, live });
  }

  it('is done for a running model, from the scenario file', async () => {
    const result = await phases('ready', 'aster-35b-a3b');
    expect(result.map((phase) => `${phase.kind}:${phase.state}`)).toEqual(['engine:done', 'file:done', 'start:done']);
  });

  it('is under way for a loading model, with how much of it is in memory', async () => {
    const result = await phases('loading', 'aster-35b-a3b');
    const start = result.find((phase) => phase.kind === 'start');
    expect(start).toMatchObject({ state: 'active', loadedMib: 8192, expectedMib: 16384 });
    expect(percentOf(8192, 16384)).toBe(50);
  });

  it('is failed for a model that did not come up, and waits for a file that is not here', async () => {
    expect((await phases('failed', 'aster-35b-a3b')).find((phase) => phase.kind === 'start')?.state).toBe('failed');
    const gale = await phases('ready', 'gale-code-24b');
    expect(gale.find((phase) => phase.kind === 'file')).toMatchObject({ state: 'active' });
  });

  it('says no percent where a figure is not known', () => {
    expect(percentOf(null, 10)).toBeNull();
    expect(percentOf(5, 0)).toBeNull();
    expect(percentOf(20, 10)).toBe(100);
  });
});

describe('the rows the fixture registers', () => {
  it('are held by the served list whatever scenario plays, once', async () => {
    const { dashboard } = await scene('empty');
    if (dashboard === null) throw new Error('the empty scenario has a dashboard');
    const added = [row({ key: 'picked' })];
    const once: Dashboard = withAdded(dashboard, added);
    expect(once.models.models.map((model) => model.key)).toEqual(['picked']);
    expect(withAdded(once, added).models.models).toHaveLength(1);
  });
});
