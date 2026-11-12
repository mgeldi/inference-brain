import { describe, expect, it } from 'vitest';

import { narrowed, viewOf } from '../../../components/domain/pickerList';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n, de, en, type I18n } from '../../../i18n';
import { buildItems, type ModelItem } from '../items';
import { lockedOf, optionOf, optionsOf, pickerWords, readinessOf, type NotReadyWhy } from '../pick';

/** The test runner's process clock (Node's `process.cpuUsage`); the app's types carry no Node globals. */
interface CpuClock {
  cpuUsage(previous?: { readonly user: number; readonly system: number }): { readonly user: number; readonly system: number };
}

// What the model picker lists and why: the rows that can start on this PC, the reason of each that
// cannot, the search, and the words in both languages, read over the same scenario files the
// fixture build draws.

async function itemsOf(scenario: Parameters<typeof loadScenario>[0]): Promise<readonly ModelItem[]> {
  const loaded = await loadScenario(scenario);
  if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  return buildItems({ dashboard: loaded.dashboard, product: loaded.product, live });
}

const EN = createI18n('en');
const DE = createI18n('de');

describe('which rows can start', () => {
  it('reads the verdict the daemon served, the weights, the engine and the downloads of the ready scenario', async () => {
    const items = await itemsOf('ready');
    const by = Object.fromEntries(items.map((item) => [item.key, readinessOf(item, 'start')]));
    expect(by).toEqual({
      // Loaded.
      'strata-swift-1-5-iq3-s': { ready: true },
      // Fits the card.
      'aster-35b-a3b': { ready: true },
      // The daemon did not judge the fit of this one: that is not a reason to hide a row.
      'borealis-27b': { ready: true },
      // The approval sidecar runs it.
      'halo-e4b': { ready: true },
      // Offloads weights to system memory and fits.
      'dune-scout-17b': { ready: true },
      'ember-flash': { ready: true },
      // The engine is not installed.
      'cinder-27b-awq': { ready: false, why: 'engine' },
      // The daemon says it does not fit (it says so first, also where the engine is missing).
      'fjord-120b': { ready: false, why: 'fit' },
      // The weights are being downloaded.
      'gale-code-24b': { ready: false, why: 'download' },
    });
  });

  it('a row whose weights are not on this PC and that no download brings is a missing file', async () => {
    const items = await itemsOf('ready');
    const gale = items.find((item) => item.key === 'gale-code-24b');
    if (gale === undefined) throw new Error('the ready scenario has gale-code-24b');
    expect(readinessOf({ ...gale, download: null, fit: { ...gale.fit, kind: 'not-here' } }, 'start')).toEqual({ ready: false, why: 'file' });
  });

  it('a loaded or loading model can always be listed, whatever the verdict says of it now', async () => {
    const items = await itemsOf('ready');
    const aster = items.find((item) => item.key === 'strata-swift-1-5-iq3-s');
    if (aster === undefined) throw new Error('the ready scenario has strata-swift-1-5-iq3-s');
    expect(readinessOf({ ...aster, fit: { ...aster.fit, kind: 'too-big' } }, 'start')).toEqual({ ready: true });
    expect(readinessOf({ ...aster, live: null, fit: { ...aster.fit, kind: 'too-big' } }, 'start')).toEqual({ ready: false, why: 'fit' });
    expect(readinessOf({ ...aster, live: null, approval: true, fit: { ...aster.fit, kind: 'engine-missing' } }, 'start')).toEqual({ ready: true });
  });

  it('splits a catalog of 150 into the rows that can start and the ones behind the toggle, each with one reason', async () => {
    const items = await itemsOf('many-models');
    expect(items).toHaveLength(150);
    const reasons = new Map<string, number>();
    for (const item of items) {
      const readiness = readinessOf(item, 'assign');
      const word = readiness.ready ? 'ready' : readiness.why;
      reasons.set(word, (reasons.get(word) ?? 0) + 1);
    }
    const count = (word: string): number => reasons.get(word) ?? 0;
    expect(count('ready')).toBeGreaterThan(60);
    const behind = (['file', 'engine', 'fit', 'download', 'remote'] satisfies NotReadyWhy[]).reduce((sum, why) => sum + count(why), 0);
    expect(behind + count('ready')).toBe(150);
    expect(count('file')).toBeGreaterThan(0);
    expect(count('engine')).toBeGreaterThan(0);
    expect(count('fit')).toBeGreaterThan(0);
    const view = viewOf(optionsOf(items, EN, 'assign'), '', '');
    expect(view.ready).toHaveLength(count('ready'));
    expect(view.notReady).toHaveLength(behind);
  });
});

describe('what a picker is for', () => {
  async function aster(): Promise<ModelItem> {
    const found = (await itemsOf('ready')).find((item) => item.key === 'aster-35b-a3b');
    if (found === undefined) throw new Error('the ready scenario has aster-35b-a3b');
    return { ...found, live: null, approval: false };
  }

  it('a model that runs on another machine is ready to be assigned, and not to be started from here', async () => {
    const item = { ...(await aster()), fit: { ...(await aster()).fit, kind: 'remote' as const } };
    expect(readinessOf(item, 'assign')).toEqual({ ready: true });
    expect(readinessOf(item, 'start')).toEqual({ ready: false, why: 'remote' });
    expect(optionOf(item, EN, 'start')).toMatchObject({ ready: false, locked: true, mark: { text: 'Runs elsewhere' } });
    expect(optionOf(item, DE, 'start').mark?.text).toBe('Läuft woanders');
    expect(optionOf(item, EN, 'assign')).toMatchObject({ ready: true, locked: false });
  });

  it('a start cannot choose a row without its files, its engine or its download, and an assignment locks nothing', () => {
    const behind: NotReadyWhy[] = ['file', 'engine', 'download', 'remote'];
    for (const why of behind) {
      expect(lockedOf({ ready: false, why }, 'start'), why).toBe(true);
      expect(lockedOf({ ready: false, why }, 'assign'), why).toBe(false);
    }
    expect(lockedOf({ ready: true }, 'start')).toBe(false);
  });

  it('a model that does not fit stays behind the toggle in both, with its reason, and can be chosen: the memory check decides', async () => {
    const item = { ...(await aster()), fit: { ...(await aster()).fit, kind: 'too-big' as const } };
    for (const purpose of ['start', 'assign'] as const) {
      expect(readinessOf(item, purpose)).toEqual({ ready: false, why: 'fit' });
      expect(optionOf(item, EN, purpose)).toMatchObject({ ready: false, locked: false, mark: { text: 'Does not fit' } });
    }
  });

  it('a start of a catalog of 150 locks every row behind the toggle but the ones that do not fit', async () => {
    const options = optionsOf(await itemsOf('many-models'), EN, 'start');
    const behind = options.filter((option) => !option.ready);
    expect(behind.length).toBeGreaterThan(0);
    for (const option of behind) expect(option.locked, option.name).toBe(option.mark?.text !== 'Does not fit');
    expect(options.filter((option) => option.ready).every((option) => !option.locked)).toBe(true);
  });

  it('reads the weights of a row from its availability, through the same reading as the Models screen', async () => {
    const loaded = await loadScenario('ready');
    if (loaded.dashboard === null) throw new Error('the ready scenario has a dashboard');
    const rows = loaded.dashboard.models.models.map((row) =>
      row.key === 'dune-scout-17b' ? { ...row, availability: 'missing' as const, available: false, artifact_available: false, fit: null } : row,
    );
    const dashboard = { ...loaded.dashboard, models: { ...loaded.dashboard.models, models: rows } };
    const live = liveStateOf({ connection: loaded.connection, dashboard, product: loaded.product });
    const items = buildItems({ dashboard, product: loaded.product, live });
    const dune = items.find((item) => item.key === 'dune-scout-17b');
    if (dune === undefined) throw new Error('the ready scenario has dune-scout-17b');
    expect(readinessOf(dune, 'start')).toEqual({ ready: false, why: 'file' });
    expect(optionOf(dune, DE, 'start')).toMatchObject({ glyph: 'none', locked: true, mark: { text: 'Datei fehlt' } });
  });

  it('a model that failed to start says why it cannot start, and not only that it failed', async () => {
    const item = await aster();
    const failed = { ...item, live: { kind: 'failed' as const, glyph: 'failed' as const, label: 'state.failed' as const }, fit: { ...item.fit, kind: 'engine-missing' as const } };
    expect(optionOf(failed, EN, 'start')).toMatchObject({ glyph: 'none', ready: false, running: false, mark: { text: 'Engine missing' } });
    const fits = { ...item, live: failed.live };
    expect(optionOf(fits, EN, 'start')).toMatchObject({ glyph: 'failed', ready: true, mark: { text: 'Failed' } });
  });
});

describe('the row of a model', () => {
  it('says ready, loaded, and why not, in a word and a glyph, in English', async () => {
    const items = await itemsOf('ready');
    const row = (key: string) => {
      const item = items.find((candidate) => candidate.key === key);
      if (item === undefined) throw new Error(`the ready scenario has ${key}`);
      return optionOf(item, EN, 'start');
    };
    expect(row('strata-swift-1-5-iq3-s')).toMatchObject({ glyph: 'ready', mark: { text: 'Loaded', tone: 'good' }, ready: true, running: true });
    expect(row('dune-scout-17b')).toMatchObject({ glyph: 'stopped', mark: null, ready: true, running: false });
    expect(row('cinder-27b-awq')).toMatchObject({ glyph: 'none', mark: { text: 'Engine missing', tone: 'quiet' }, ready: false });
    expect(row('fjord-120b')).toMatchObject({ glyph: 'none', mark: { text: 'Does not fit' }, ready: false });
    expect(row('gale-code-24b')).toMatchObject({ glyph: 'dl', mark: { text: 'Downloading' }, ready: false });
  });

  it('says the same in German', async () => {
    const items = await itemsOf('ready');
    const marks = Object.fromEntries(items.map((item) => [item.key, optionOf(item, DE, 'start').mark?.text ?? null]));
    expect(marks).toEqual({
      'aster-35b-a3b': null,
      'strata-swift-1-5-iq3-s': 'Geladen',
      'borealis-27b': null,
      'cinder-27b-awq': 'Engine fehlt',
      'dune-scout-17b': null,
      'ember-flash': null,
      'fjord-120b': 'Passt nicht',
      'gale-code-24b': 'Lädt herunter',
      'halo-e4b': 'Freigabe',
    });
    const first = items[0];
    if (first === undefined) throw new Error('the ready scenario has rows');
    const missing = optionOf({ ...first, live: null, approval: false, download: null, fit: { ...first.fit, kind: 'not-here' } }, DE, 'start');
    expect(missing.mark?.text).toBe('Datei fehlt');
  });

  it('shows quant, context and engine, in that order, and leaves out what the row does not have', async () => {
    const items = await itemsOf('ready');
    const aster = items.find((item) => item.key === 'aster-35b-a3b');
    if (aster === undefined) throw new Error('the ready scenario has aster-35b-a3b');
    expect(optionOf(aster, EN, 'start').facts).toEqual(['Q4_K_XL', '256K', 'llama.cpp']);
    expect(optionOf({ ...aster, row: { ...aster.row, quant: '', context: 0 } }, EN, 'start').facts).toEqual(['llama.cpp']);
  });
});

describe('the search over a catalog', () => {
  it('finds a row by its name, quant, context and engine', async () => {
    const options = optionsOf(await itemsOf('ready'), EN, 'assign');
    const keys = (query: string): string[] => narrowed(options, query).map((row) => row.key);
    expect(keys('borealis')).toEqual(['borealis-27b']);
    expect(keys('IQ2')).toEqual(['ember-flash']);
    expect(keys('awq')).toEqual(['cinder-27b-awq']);
    expect(keys('polystrata')).toEqual(['ember-flash']);
    expect(keys('256k')).toEqual(['aster-35b-a3b']);
    expect(keys('262144')).toEqual(['aster-35b-a3b']);
    expect(keys('vllm')).toEqual(['cinder-27b-awq', 'fjord-120b']);
    expect(keys('q4km')).toEqual(['borealis-27b', 'dune-scout-17b']);
    expect(keys('no such model')).toEqual([]);
  });

  it('keeps the rows behind the toggle out of the first group and counts them for the search', async () => {
    const options = optionsOf(await itemsOf('ready'), EN, 'assign');
    const view = viewOf(options, 'vllm', '');
    expect(view.ready).toEqual([]);
    expect(view.notReady.map((row) => row.key)).toEqual(['cinder-27b-awq', 'fjord-120b']);
  });

  it('narrows 150 rows twenty times in a few milliseconds', async () => {
    const clock = (globalThis as unknown as { process: CpuClock }).process;
    const options = optionsOf(await itemsOf('many-models'), EN, 'assign');
    const started = clock.cpuUsage();
    for (let n = 0; n < 200; n += 1) viewOf(options, n % 2 === 0 ? 'q4 llama' : 'vllm 128k', '');
    const used = clock.cpuUsage(started);
    expect((used.user + used.system) / 1000).toBeLessThan(500);
  });
});

describe('the words of the picker', () => {
  const sample = (i18n: I18n) => {
    const words = pickerWords(i18n);
    return {
      toggle: words.showNotReady(12),
      none: words.noMatch('xyz'),
      results: [words.results(1), words.results(75)],
    };
  };

  it('are complete in English', () => {
    expect(sample(EN)).toEqual({
      toggle: 'Show models that are not ready (12)',
      none: 'No model matches “xyz”.',
      results: ['1 model listed', '75 models listed'],
    });
  });

  it('are complete in German', () => {
    expect(sample(DE)).toEqual({
      toggle: 'Modelle zeigen, die nicht bereit sind (12)',
      none: 'Kein Modell passt zu „xyz“.',
      results: ['1 Modell gelistet', '75 Modelle gelistet'],
    });
  });

  it('have the same keys in both catalogs, and no second person', () => {
    expect(Object.keys(de.modelPicker).sort()).toEqual(Object.keys(en.modelPicker).sort());
    expect(Object.keys(de.modelPicker.why).sort()).toEqual(Object.keys(en.modelPicker.why).sort());
    const all = JSON.stringify([en.modelPicker, de.modelPicker]);
    expect(all).not.toMatch(/\b(you|your)\b/i);
    expect(all).not.toMatch(/(?<!\p{L})(du|dein|deine|Sie|Ihre|Ihr)(?!\p{L})/u);
  });
});

describe('the facts of an option', () => {
  it('shows no "unspecified" quantisation', async () => {
    // WIN-140: a file that states no quantisation read "unspecified" in the role picker.
    const [first] = await itemsOf('ready');
    if (first === undefined) throw new Error('the ready scenario has rows');
    const unnamed: ModelItem = { ...first, row: { ...first.row, quant: 'unspecified' } };
    expect(optionOf(unnamed, EN, 'assign').facts.join(' ')).not.toContain('unspecified');
  });
});
