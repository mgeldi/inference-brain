import { VLLM_RELEASES, isModelId, releaseArgs, supportsVllmReleases } from '../vllmReleases';
import { describe, expect, it } from 'vitest';

import type { Dashboard, ProductSnapshot } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { DEFAULT_CONTEXT, draftOf, errorsOf, extensionOf, keyOf, nameFrom, runtimeFor } from '../addModel';
import { buildItems, downloadOf, type ModelItem } from '../items';
import { countsOf, narrow, ordered, shownFilter, visibleFilters } from '../list';
import { actionOf, barLabel, bytesText, contextText, fileSizeText, sizeText, tagsOf, verdictOf } from '../words';
import { gbText } from '../../../lib/size';

/** The test runner's process clock (Node's `process.cpuUsage`); the app's types carry no Node globals. */
interface CpuClock {
  cpuUsage(previous?: { readonly user: number; readonly system: number }): { readonly user: number; readonly system: number };
}

// The fit, the grouping, the search and the sort of the Models screen, read over the same scenario
// files the fixture build draws, and over small synthetic rows for the edges.

const GIB = 1024 ** 3;

async function ready(): Promise<{ dashboard: Dashboard; product: ProductSnapshot }> {
  const scenario = await loadScenario('ready');
  if (scenario.dashboard === null) throw new Error('the ready scenario has a dashboard');
  return { dashboard: scenario.dashboard, product: scenario.product };
}

async function itemsOf(scenario: Parameters<typeof loadScenario>[0]): Promise<readonly ModelItem[]> {
  const loaded = await loadScenario(scenario);
  if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  return buildItems({ dashboard: loaded.dashboard, product: loaded.product, live });
}

describe('the rows of the ready scenario', () => {
  it('every row carries the daemon\'s word on its fit, and the groups are the ones a person would name', async () => {
    const items = await itemsOf('ready');
    const by = Object.fromEntries(items.map((item) => [item.key, [item.fit.kind, item.group]]));
    // The daemon judges every engine by its own rule and the window draws what it served:
    // a PolyStrata row whose experts the card's cache cannot all hold is `system_memory`; a vLLM
    // row whose weights alone are past its share of the card is `does_not_fit`, and a
    // `does_not_fit` is said even of a row whose engine is missing; a FreeToken row that states no
    // knob that moves weights is a resident launch on the first card and fits it; a FreeToken row
    // that moves weights off the card (no source says where its weights stand), and a launch the
    // daemon has no figures for (a file not on this PC), stay `unknown`.
    expect(by).toEqual({
      'aster-35b-a3b': ['gpu', 'ready'],
      'borealis-27b': ['unknown', 'ready'],
      'strata-swift-1-5-iq3-s': ['system', 'ready'],
      'cinder-27b-awq': ['engine-missing', 'attention'],
      'dune-scout-17b': ['system', 'ready'],
      'ember-flash': ['system', 'ready'],
      'fjord-120b': ['too-big', 'attention'],
      'gale-code-24b': ['unknown', 'other'],
      'halo-e4b': ['gpu', 'ready'],
    });
    // AR2 adds the Archive chip: the same three counts, plus the archived cards, which `ready` has none of.
    expect(countsOf(items)).toEqual({ all: 9, ready: 6, attention: 2, archive: 0 });
  });

  it('the bar of a row is the parts the daemon served for it, and a row it did not judge has none', async () => {
    const items = await itemsOf('ready');
    const aster = items.find((item) => item.key === 'aster-35b-a3b')?.fit;
    const dune = items.find((item) => item.key === 'dune-scout-17b')?.fit;
    const borealis = items.find((item) => item.key === 'borealis-27b')?.fit;
    const ember = items.find((item) => item.key === 'ember-flash')?.fit;
    const gale = items.find((item) => item.key === 'gale-code-24b')?.fit;
    expect(aster).toMatchObject({ kind: 'gpu', ramGb: 0, placed: true });
    expect(aster?.gpuGb).toBeCloseTo((21913 + 4096 + 2048) / 1024);
    expect(dune).toMatchObject({ kind: 'system', gpuGb: 3, placed: true });
    expect(dune?.ramGb).toBeCloseTo(66969 / 1024);
    // A FreeToken row that moves weights off the card (`--moe-strategy offload` beside its
    // `--gpu`): no source says what stays on the card, so the daemon serves no parts for it.
    expect(borealis).toMatchObject({ kind: 'unknown', gpuGb: 0, ramGb: 0, placed: false });
    // The Pack rule of a PolyStrata row: the dense part (12288), the whole cache (1024), the
    // reserve and the allowance (4096 + 2048) stand on the card, and the engine's cache holds
    // the 12288 MiB of the 90112 of experts the card has left (31744 − 19456), so the card has
    // 12288 + 12288 + 1024 + 6144 and the file cache the other 77824.
    expect(ember).toMatchObject({ kind: 'system', gpuGb: (24576 + 1024 + 6144) / 1024, placed: true });
    expect(ember?.ramGb).toBeCloseTo(77824 / 1024);
    // The launch the daemon has no figures for (its file is not on this PC) carries no split.
    expect(gale).toMatchObject({ kind: 'unknown', gpuGb: 0, ramGb: 0, placed: false });
  });

  it('the running model has its live state on its own row, and the sidecar its own pill', async () => {
    const items = await itemsOf('ready');
    expect(items.find((item) => item.key === 'strata-swift-1-5-iq3-s')?.live).toMatchObject({ kind: 'ready', glyph: 'ready' });
    expect(items.filter((item) => item.live !== null)).toHaveLength(1);
    expect(items.filter((item) => item.approval).map((item) => item.key)).toEqual(['halo-e4b']);
  });

  it('the download is found by its label and not by a model key the job does not have', async () => {
    const items = await itemsOf('ready');
    const gale = items.find((item) => item.key === 'gale-code-24b');
    expect(gale?.download?.percent).toBe(38);
    expect(gale?.glyph).toBe('dl');
    expect(items.filter((item) => item.download !== null)).toHaveLength(1);
  });

  it('two files of one repository are two downloads', async () => {
    const { dashboard, product } = await ready();
    const [row] = dashboard.models.models;
    const [job] = product.jobs;
    if (row === undefined || job === undefined) throw new Error('the scenario has both');
    const of = (file: string) => downloadOf({ ...row, artifact_available: false, model_ref: 'acme/widget', file: `C:\\models\\${file}` }, [{ ...job, stage: 'downloading', status: 'running', label: 'Download widget-Q4.gguf of acme/widget' }]);
    expect(of('widget-Q4.gguf')).not.toBeNull();
    expect(of('widget-Q8.gguf')).toBeNull();
  });

  it('a download of a row whose file is here is nobody\'s download', async () => {
    const { dashboard, product } = await ready();
    const here = dashboard.models.models.find((candidate) => candidate.key === 'aster-35b-a3b');
    expect(here).toBeDefined();
    if (here !== undefined) expect(downloadOf(here, product.jobs.map((job) => ({ ...job, label: 'Download Aster 35B-A3B' })))).toBeNull();
  });

  it('a lent GPU is shown on the model it was lent from while that model is loaded', async () => {
    const loaded = await loadScenario('lease');
    if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
    const dashboard = { ...loaded.dashboard, status: { ...loaded.dashboard.status, model: 'aster-35b-a3b' } };
    const live = liveStateOf({ connection: loaded.connection, dashboard, product: loaded.product });
    const items = buildItems({ dashboard, product: loaded.product, live });
    expect(items.find((item) => item.live !== null)).toMatchObject({ key: 'aster-35b-a3b', live: { kind: 'lent' } });
  });

  it('a catalog of 150 is built and narrowed in a few milliseconds', async () => {
    // CPU time, not the wall clock: the gate runs beside build lanes, and a loaded machine stretches
    // the wall clock of the same work (seen at 880 ms under a load of 40).
    const clock = (globalThis as unknown as { process: CpuClock }).process;
    const started = clock.cpuUsage();
    const items = await itemsOf('many-models');
    expect(items).toHaveLength(150);
    for (let n = 0; n < 20; n += 1) ordered(narrow(items, 'ready', 'q4'), 'fit', 'en');
    const used = clock.cpuUsage(started);
    expect((used.user + used.system) / 1000).toBeLessThan(500);
  });
});

describe('narrowing and ordering', () => {
  it('a search reads the key, the name, the alias and the repository', async () => {
    const items = await itemsOf('ready');
    expect(narrow(items, 'all', 'borealis').map((item) => item.key)).toEqual(['borealis-27b']);
    expect(narrow(items, 'all', 'Dune-Scout-17B').map((item) => item.key)).toEqual(['dune-scout-17b']);
    expect(narrow(items, 'all', 'acme-labs/halo').map((item) => item.key)).toEqual(['halo-e4b']);
    expect(narrow(items, 'all', '27b awq')).toHaveLength(1);
    expect(narrow(items, 'all', 'nothing like this')).toHaveLength(0);
    expect(narrow(items, 'all', '   ')).toHaveLength(9);
  });

  it('a chip and a search narrow together', async () => {
    const items = await itemsOf('ready');
    expect(narrow(items, 'attention', '').map((item) => item.key)).toEqual(['cinder-27b-awq', 'fjord-120b']);
    expect(narrow(items, 'attention', 'fjord').map((item) => item.key)).toEqual(['fjord-120b']);
    expect(narrow(items, 'ready', 'fjord')).toHaveLength(0);
  });

  it('by fit: the running model, what fits, system memory, the rest; inside a group the most parameters first', async () => {
    const items = await itemsOf('ready');
    // The two rows that fit the card (Aster 35B, then the resident FreeToken row Halo, which
    // states no parameters) come first; two rows stand in system memory (the offload and the
    // PolyStrata pack), so they share rank 2 and stand by their total parameters (Ember 235, Dune
    // Scout 109; `orders.test.ts` has every rule of the tie); the FreeToken row the daemon cannot
    // place and the row whose file is not here come next; the vLLM row that is past its share of
    // the card is the last of all, behind the missing engine.
    expect(ordered(items, 'fit', 'en').map((item) => item.key)).toEqual([
      'strata-swift-1-5-iq3-s',
      'aster-35b-a3b',
      'halo-e4b',
      'ember-flash',
      'dune-scout-17b',
      'borealis-27b',
      'gale-code-24b',
      'cinder-27b-awq',
      'fjord-120b',
    ]);
  });

  it('by name in the language of the window, and by size largest first with unknown last', async () => {
    const items = await itemsOf('ready');
    expect(ordered(items, 'name', 'en').map((item) => item.name)[0]).toBe('Aster 35B-A3B');
    expect(ordered(items, 'size', 'en').map((item) => item.key).slice(0, 2)).toEqual(['ember-flash', 'strata-swift-1-5-iq3-s']);
    expect(ordered(items, 'size', 'en').map((item) => item.key).at(-1)).toBe('gale-code-24b');
  });

  it('by the date the file arrived, newest first and oldest first, with the undated rows last', async () => {
    const items = await itemsOf('ready');
    // The scenario's own dates (the product read them of each file): aster is the oldest file on
    // this PC and halo the newest; three rows have no date at all — a file that is not here, a
    // remote row and a directory — and they stand at the end of **both** date orders, in the
    // catalog's order, so the list never hides a model behind an invented date.
    const dated = items.filter((item) => item.addedMs !== null).map((item) => item.key);
    const undated = items.filter((item) => item.addedMs === null).map((item) => item.key);
    expect(dated).toEqual(['aster-35b-a3b', 'borealis-27b', 'dune-scout-17b', 'ember-flash', 'halo-e4b', 'strata-swift-1-5-iq3-s']);
    expect(undated).toEqual(['cinder-27b-awq', 'fjord-120b', 'gale-code-24b']);

    expect(ordered(items, 'newest', 'en').map((item) => item.key)).toEqual([...dated.slice().reverse(), ...undated]);
    expect(ordered(items, 'oldest', 'en').map((item) => item.key)).toEqual([...dated, ...undated]);
  });

  it('the date of a row is the catalog row\'s, read once per row of the served list', async () => {
    const items = await itemsOf('ready');
    const byKey = new Map(items.map((item) => [item.key, item.addedMs]));
    for (const row of (await ready()).product.catalog.models) {
      expect(byKey.get(row.key)).toBe(row.artifact_modified_ms);
    }
  });
});

describe('the words of a row', () => {
  it('say the verdict in both languages, never by colour alone', async () => {
    const items = await itemsOf('ready');
    const en = createI18n('en');
    const de = createI18n('de');
    const aster = items.find((item) => item.key === 'aster-35b-a3b');
    const cinder = items.find((item) => item.key === 'cinder-27b-awq');
    const dune = items.find((item) => item.key === 'dune-scout-17b');
    const borealis = items.find((item) => item.key === 'borealis-27b');
    const fjord = items.find((item) => item.key === 'fjord-120b');
    if (aster === undefined || cinder === undefined || dune === undefined || borealis === undefined || fjord === undefined) {
      throw new Error('rows of the ready scenario');
    }
    expect(verdictOf(aster, en)).toEqual({ tone: 'good', label: 'Fits the graphics card' });
    expect(verdictOf(dune, de)).toEqual({ tone: 'half', label: 'Nutzt auch Arbeitsspeicher' });
    // The Stream rule's verdict on a FreeToken row that moves weights off the card: no source says
    // where they stand, so the daemon served `unknown` and no parts.
    expect(verdictOf(borealis, en)).toEqual({ tone: 'idle', label: 'Not judged yet' });
    expect(verdictOf(cinder, en)).toEqual({ tone: 'missing', label: 'Engine missing: vLLM is not installed' });
    // The Share rule judged the row's split (`weights_gpu_mib: 64921, kv_mib: null, overhead_mib:
    // 2048`: a vLLM directory states no model dimensions, so the cache is unstated and the weights
    // and the allowance alone are 66969 MiB meant for the card) against the 27852 MiB of the card
    // its `--gpu-memory-utilization 0.85` takes, and said it past: the cache only adds. The bar
    // draws the card full to the budget and the rest in the colour of what does not fit:
    // 66969 − 31744 = 35225 MiB = 34.4 GB. A `does_not_fit` is said even of a row whose engine
    // is missing, so it is no longer a setup row.
    expect(verdictOf(fjord, en)).toEqual({ tone: 'no', label: 'Does not fit \u00b7 34.4\u00A0GB too much' });
    expect(verdictOf(fjord, de)).toEqual({ tone: 'no', label: 'Passt nicht \u00b7 34,4\u00A0GB zu viel' });
    expect(barLabel(fjord, en)).toBe('31\u00A0GB on the graphics card, 34.4\u00A0GB do not fit');
    // The card says the placement visibly, figures first, and names its other figure as the file's.
    expect(verdictOf(dune, de, true)).toEqual({ tone: 'half', label: barLabel(dune, de) });
    expect(verdictOf(dune, de, true).label).not.toContain('Nutzt auch');
    expect(verdictOf(fjord, de, true)).toEqual(verdictOf(fjord, de));
    expect(fileSizeText(dune, de)).toBe(`Datei ${sizeText(dune, de) ?? ''}`);
    expect(barLabel(dune, en)).toBe('3\u00A0GB graphics card · 65.4\u00A0GB system memory');
  });

  it('a bar that has no split says why, and a size is gigabytes from one up', async () => {
    const items = await itemsOf('ready');
    const en = createI18n('en');
    const gale = items.find((item) => item.key === 'gale-code-24b');
    const ember = items.find((item) => item.key === 'ember-flash');
    const dune = items.find((item) => item.key === 'dune-scout-17b');
    if (gale === undefined || ember === undefined || dune === undefined) throw new Error('rows of the ready scenario');
    // The row the daemon has no figures for carries no split, and its file is not on this PC
    // (it is on its way), so the bar has no size to read out either: the bar says why.
    expect(barLabel(gale, en)).toBe('No size known');
    // The Pack rule's split: 12288 of dense part and 12288 of cached experts + 1024 + 6144 on the
    // card, the other 77824 of experts in the file cache.
    expect(barLabel(ember, en)).toBe('31\u00A0GB graphics card · 76\u00A0GB system memory');
    expect(sizeText(dune, en)).toBe('65.4\u00A0GB');
    expect(bytesText(100 * GIB, en)).toBe('100\u00A0GB');
    expect(gbText(createI18n('de'), 21.4)).toBe('21,4\u00A0GB');
    expect(contextText(262144, en)).toBe('256K');
  });

  it('tags: format, mixture of experts, vision and the engine, which is dashed when it is not installed', async () => {
    const items = await itemsOf('ready');
    const en = createI18n('en');
    const found = items.find((item) => item.key === 'aster-35b-a3b');
    const cinder = items.find((item) => item.key === 'cinder-27b-awq');
    if (found === undefined || cinder === undefined) throw new Error('rows of the ready scenario');
    // The tag is the daemon's word that the row's launch reads images, not a capability word of the catalog.
    const aster = { ...found, row: { ...found.row, vision: true } };
    expect(tagsOf({ ...found, row: { ...found.row, vision: false } }, en)).not.toContain('Images');
    expect(tagsOf({ ...aster, row: { ...aster.row, vision: null } }, en)).not.toContain('Images');
    expect(tagsOf({ ...found, row: { ...found.row, vision: false, capabilities: ['vision'] } }, en)).not.toContain('Images');
    expect(tagsOf(aster, en)).toEqual(['Q4_K_XL', 'MoE · 3B active', 'Images', 'llama.cpp']);
    expect(tagsOf(cinder, en)).toEqual(['AWQ 4-bit', { label: 'vLLM', missing: true }]);
    expect(tagsOf({ ...cinder, row: { ...cinder.row, quant: 'unspecified' } }, en)).toEqual([{ label: 'vLLM', missing: true }]);
    // the simple mode's card leaves the format and the mixture of experts to the expert
    expect(tagsOf(aster, en, true)).toEqual(['Images', 'llama.cpp']);
    expect(tagsOf(cinder, en, true)).toEqual([{ label: 'vLLM', missing: true }]);
  });

  it('one action per row, from where it stands', async () => {
    const items = await itemsOf('ready');
    const live = liveStateOf({ connection: 'connected', dashboard: (await ready()).dashboard, product: (await ready()).product });
    const action = (key: string) => {
      const item = items.find((candidate) => candidate.key === key);
      if (item === undefined) throw new Error(key);
      return actionOf(item, live);
    };
    expect(action('strata-swift-1-5-iq3-s')).toMatchObject({ kind: 'state', glyph: 'ready' });
    expect(action('halo-e4b')).toMatchObject({ kind: 'state', label: 'models.approval' });
    expect(action('gale-code-24b')).toMatchObject({ kind: 'state', glyph: 'dl', progress: 38 });
    expect(action('cinder-27b-awq')).toEqual({ kind: 'set-up' });
    // The daemon says this one does not fit, and a verdict refuses nothing: the row is offered a
    // switch and the memory preflight (the modal) decides. It is no longer a "set up the engine"
    // row; `cinder`, whose engine really is missing, still is one.
    expect(action('fjord-120b')).toEqual({ kind: 'load', label: 'switch', blocked: false });
    expect(action('borealis-27b')).toEqual({ kind: 'load', label: 'switch', blocked: false });
  });
});

describe('the add-a-model form', () => {
  const runtimes = [
    { id: 'vllm-0.4', backend: 'vllm' },
    { id: 'llama-cpp-b1', backend: 'llama-cpp' },
  ] as unknown as ProductSnapshot['runtimes'];
  const support = [
    { backend: 'vllm', model_formats: ['safetensors'] },
    { backend: 'llama-cpp', model_formats: ['gguf'] },
  ];
  const form = { path: '~/models/m/m-q4.gguf', name: 'My model', runtimeId: 'llama-cpp-b1', context: DEFAULT_CONTEXT };

  it('wants a path, a name, an installed engine and a whole context above zero', () => {
    expect(errorsOf(form, runtimes)).toEqual({});
    expect(errorsOf({ ...form, path: '  ' }, runtimes)).toEqual({ path: 'models.addSheet.needPath' });
    expect(errorsOf({ ...form, name: '' }, runtimes)).toEqual({ name: 'models.addSheet.needName' });
    expect(errorsOf({ ...form, runtimeId: 'gone' }, runtimes)).toEqual({ engine: 'models.addSheet.needEngine' });
    for (const bad of ['0', '-4', '3.5', 'many', '', '4294967296']) {
      expect(errorsOf({ ...form, context: bad }, runtimes), bad).toEqual({ context: 'models.addSheet.needContext' });
    }
    expect(errorsOf({ ...form, context: '32 768' }, runtimes)).toEqual({});
  });

  it('builds the action a catalog accepts: a key made from the name, unique against the catalog', () => {
    const draft = draftOf(form, runtimes, new Set(['my-model']));
    expect(draft).toMatchObject({
      key: 'my-model-2',
      display_name: 'My model',
      backend: 'llama-cpp',
      runtime_id: 'llama-cpp-b1',
      artifact: '~/models/m/m-q4.gguf',
      model_ref: null,
      context: 32768,
    });
    expect(draftOf({ ...form, name: '' }, runtimes, new Set())).toBeNull();
  });

  it('registers each new vLLM release by model ID without a local path or a weight download', () => {
    const current = [{ id: 'my-vllm', backend: 'vllm', version: '0.34.0' }] as unknown as ProductSnapshot['runtimes'];
    for (const release of VLLM_RELEASES) {
      const choice = { ...form, path: '', name: release.label, runtimeId: 'my-vllm', modelRef: release.value };
      expect(errorsOf(choice, current)).toEqual({});
      expect(draftOf(choice, current, new Set())).toMatchObject({ backend: 'vllm', runtime_id: 'my-vllm', artifact: '', model_ref: release.value });
    }
    for (const release of VLLM_RELEASES) {
      expect(releaseArgs(release.value)).not.toContain('--trust-remote-code');
      expect(releaseArgs(release.value)).toContain('--tool-call-parser');
    }
    expect(releaseArgs('MiniMaxAI/MiniMax-M3.1-Flash')).toContain('128');
    const custom = { ...form, runtimeId: 'my-vllm', path: '', modelRef: 'example-org/Chat-1' };
    expect(draftOf(custom, current, new Set())).toMatchObject({ artifact: '', model_ref: custom.modelRef, fields: { args: [] } });
    for (const id of ['file:///tmp/local', '../repo', 'repo/name/path', 'owner/repo@branch', 'owner/repo --trust-remote-code']) {
      expect(isModelId(id)).toBe(false);
      expect(draftOf({ ...custom, modelRef: id }, current, new Set())).toBeNull();
    }
    expect(supportsVllmReleases('0.34.0')).toBe(true);
    expect(supportsVllmReleases('0.33.0')).toBe(false);
    expect(supportsVllmReleases('')).toBe(false);
  });

  it('keys are letters, digits and dashes, never empty and never long', () => {
    expect(keyOf('Qwen 3.6 (35B) — Q4', new Set())).toBe('qwen-3-6-35b-q4');
    expect(keyOf('***', new Set())).toBe('model');
    expect(keyOf('a'.repeat(200), new Set())).toHaveLength(64);
  });

  it('a picked file suggests a name and the engine that reads its format', () => {
    expect(nameFrom('/data/models/dune/dune-scout-q4.gguf')).toBe('dune-scout-q4');
    expect(nameFrom('D:\\Models\\Dune\\')).toBe('Dune');
    expect(extensionOf('~/models/x/y.GGUF')).toBe('gguf');
    expect(extensionOf('~/models/folder')).toBeNull();
    expect(runtimeFor('~/m/y.gguf', runtimes, support)).toBe('llama-cpp-b1');
    expect(runtimeFor('~/models/folder', runtimes, support)).toBe('vllm-0.4');
    expect(runtimeFor('~/m/y.gguf', [], support)).toBeNull();
  });

  it('preselects the engine the windows PC has for a file or a folder only it reads', async () => {
    const { product } = await loadScenario('windows');
    const { runtimes: installed, support: matrix } = product;
    expect(runtimeFor('C:\\models\\qwen3-4b.ftw', installed, matrix)).toBe('freetoken-0.4.1');
    expect(runtimeFor('C:\\models\\qwen3-4b', installed, matrix)).toBe('freetoken-0.4.1');
    expect(runtimeFor('C:\\models\\qwen3_8_27b.ninfer', installed, matrix)).toBe('ninfer-0.7.0');
    expect(runtimeFor('C:\\models\\Qwen3.5-2B-Q4_K_M.gguf', installed, matrix)).toBe('llama-cpp-b13677');
  });
});

describe('the filter chips that stand (AA1)', () => {
  it('hides attention and archive while their count is zero, and keeps all and ready always', () => {
    expect(visibleFilters({ all: 8, ready: 5, attention: 2, archive: 0 })).toEqual(['all', 'ready', 'attention']);
    expect(visibleFilters({ all: 8, ready: 5, attention: 0, archive: 3 })).toEqual(['all', 'ready', 'archive']);
    expect(visibleFilters({ all: 1, ready: 1, attention: 0, archive: 0 })).toEqual(['all', 'ready']);
  });

  it('a filter the control does not show cannot be current: the screen falls back to all', () => {
    expect(shownFilter({ all: 8, ready: 5, attention: 2, archive: 0 }, 'archive')).toBe('all');
    expect(shownFilter({ all: 8, ready: 5, attention: 0, archive: 3 }, 'attention')).toBe('all');
    expect(shownFilter({ all: 8, ready: 5, attention: 2, archive: 3 }, 'archive')).toBe('archive');
    expect(shownFilter({ all: 8, ready: 5, attention: 2, archive: 0 }, 'all')).toBe('all');
  });
});
