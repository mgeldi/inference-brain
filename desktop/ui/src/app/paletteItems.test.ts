import { describe, expect, it } from 'vitest';

import { loadScenario } from '../api/fixtureData';
import { MAX_MODEL_RESULTS, actionEntries, askedSection, asksToAdd, fold, filterEntries, modelEntries, pageEntries, recommendationEntry, score, type ActionWords } from './paletteItems';
import { de } from '../i18n/de';
import { en } from '../i18n/en';
import { ALL_PAGES } from './routes';

const label = (title: string) => title;

describe('the palette search', () => {
  it('folds case and accents', () => {
    expect(fold('Größe für Ärger')).toBe('große fur arger');
    expect(score('fur', 'Für')).toBeGreaterThan(0);
    expect(score('QWEN', 'qwen3-coder')).toBeGreaterThan(0);
  });

  it('needs every word of the query to match, in any order', () => {
    expect(score('coder qwen', 'Qwen3 Coder 30B')).toBeGreaterThan(0);
    expect(score('coder llama', 'Qwen3 Coder 30B')).toBe(0);
  });

  it('ranks a start of the text over a start of a word over the middle of a word', () => {
    const start = score('mod', 'Models');
    const word = score('mod', 'Open models');
    const inside = score('mod', 'Remodel');

    expect(start).toBeGreaterThan(word);
    expect(word).toBeGreaterThan(inside);
    expect(inside).toBeGreaterThan(0);
  });

  it('lists the pages by their shown names, best match first, and keeps all of them for an empty query', () => {
    const entries = pageEntries(ALL_PAGES, (page) => label(page.path.replace('/', '') || 'start'));

    expect(filterEntries(entries, '').map((entry) => entry.id)).toHaveLength(ALL_PAGES.length);
    expect(filterEntries(entries, 'ro').map((entry) => entry.id)).toEqual(['page:/roles']);
    expect(filterEntries(entries, 'zzz')).toEqual([]);
  });

  it('finds the way back to the recommendation by its name and by the setup’s, and opens it on that step', () => {
    for (const words of [en, de]) {
      const entry = recommendationEntry((page) => (page.title === 'nav.recommend' ? words.nav.recommend : words.nav.setup));
      expect(filterEntries([entry], words === de ? 'Einricht' : 'set up').map((hit) => hit.id)).toEqual(['page:recommendation']);
      expect(filterEntries([entry], words === de ? 'Empfehlung' : 'recommended')).toHaveLength(1);
      expect(entry).toMatchObject({ kind: 'page', page: { path: '/wizard' }, state: { step: 'recommend', pair: null } });
    }
  });

  it('puts the running model first and searches name, key, repository, engine and quant', async () => {
    const scenario = await loadScenario('ready');
    const entries = modelEntries(scenario.dashboard);

    expect(entries).toHaveLength(9);
    expect(entries[0]).toMatchObject({ kind: 'model', running: true });
    const quant = entries.find((entry) => entry.kind === 'model' && entry.row.key === 'borealis-27b');
    expect(filterEntries(entries, 'Q4_K_M').map((entry) => entry.id)).toContain(quant?.id);
    expect(filterEntries(entries, 'borealis')[0]?.id).toBe('model:borealis-27b');
    expect(modelEntries(null)).toEqual([]);
  });

  it('can be told to stop at a number of models, however many the catalog holds', async () => {
    const many = await loadScenario('many-models');
    const entries = modelEntries(many.dashboard);

    expect(entries.length).toBeGreaterThan(MAX_MODEL_RESULTS);
    expect(filterEntries(entries, '').slice(0, MAX_MODEL_RESULTS)).toHaveLength(MAX_MODEL_RESULTS);
  });

  // WIN-230: the palette finds the window's main actions, worded in the window's language.
  const words: ActionWords = {
    start: (model) => `Start ${model}`,
    stop: (model) => `Stop ${model}`,
    switchTo: (model) => `Switch to ${model}`,
    startWords: 'start load',
    stopWords: 'stop unload',
    add: 'Add a model',
    addWords: 'add new model',
    copyAddress: 'Copy the address for apps',
    copyWords: 'copy address port',
    section: (id) => `Settings: ${id}`,
    sectionWords: (id) => (id === 'gateway' ? 'port gateway' : id === 'appearance' ? 'theme dark' : ''),
  };

  it('offers to stop the model that runs, to switch to the others, to add one, to copy the address and to open a section', async () => {
    const dashboard = (await loadScenario('ready')).dashboard;
    if (dashboard === null) throw new Error('the ready scenario has a dashboard');
    const running = dashboard.status.model;
    const entries = actionEntries(dashboard, words, true);
    const ids = entries.map((entry) => entry.id);

    expect(ids).toContain('action:stop');
    expect(ids).not.toContain('action:start');
    expect(ids).toContain('action:add');
    expect(ids).toContain('action:copy');
    expect(ids).toContain('action:settings:connection');
    expect(ids).not.toContain(`action:switch:${String(running)}`);
    expect(ids.filter((id) => id.startsWith('action:switch:'))).toHaveLength(dashboard.models.models.length - 1);
    expect(filterEntries(entries, 'port').map((entry) => entry.id)).toEqual(['action:settings:gateway', 'action:copy']);
    expect(filterEntries(entries, 'theme').map((entry) => entry.id)).toEqual(['action:settings:appearance']);
    expect(filterEntries(entries, 'switch borealis').map((entry) => entry.id)).toEqual(['action:switch:borealis-27b']);
    expect(filterEntries(entries, 'stop')[0]).toMatchObject({ kind: 'action', run: { kind: 'stop' } });
    expect(filterEntries(entries, 'add model')[0]).toMatchObject({ run: { kind: 'go', path: '/models', state: { add: true } } });
    // The empty palette lists only the few that are not one per model or per section.
    expect(entries.filter((entry) => entry.kind === 'action' && !entry.onQuery).map((entry) => entry.id)).toEqual(['action:stop', 'action:add', 'action:copy']);
  });

  it('offers to start the default model when none runs, and no copy without an address', async () => {
    const dashboard = (await loadScenario('ready')).dashboard;
    if (dashboard === null) throw new Error('the ready scenario has a dashboard');
    const idle = { ...dashboard, status: { ...dashboard.status, model: null } };
    const ids = actionEntries(idle, words, false).map((entry) => entry.id);
    expect(ids).toContain('action:start');
    expect(ids).not.toContain('action:stop');
    expect(ids).not.toContain('action:copy');
    expect(actionEntries(null, words, false).map((entry) => entry.id)[0]).toBe('action:add');
  });

  it('reads the asks a palette action lands with', () => {
    expect(asksToAdd({ add: true })).toBe(true);
    expect(asksToAdd(null)).toBe(false);
    expect(askedSection({ section: 'gateway' })).toBe('gateway');
    expect(askedSection({ section: 'nonesuch' })).toBeNull();
    expect(askedSection(undefined)).toBeNull();
  });
});
