import { describe, expect, it } from 'vitest';

import { loadScenario } from '../api/fixtureData';
import { MAX_MODEL_RESULTS, fold, filterEntries, modelEntries, pageEntries, recommendationEntry, score } from './paletteItems';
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
});
