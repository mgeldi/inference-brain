import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { fixturePairs } from '../../../api/fixturePairs';
import { PairRecommendationSchema } from '../../../api/pairs';
import wire from '../../../api/wire/pairs.json';
import { OPENING_PURPOSE, choicesOf, engineGroupsOf } from '../../wizard/pairs';
import { isHere, pairSuggestionsOf } from '../pairRows';

// "Suitable for this PC" read only the tuning recipes, which ship as examples: the installed app said
// "No tested suggestions are available yet" on a PC the recommendation had pairs for. The rows are now
// the recommendation's pairs, read here from what the Rust types write (`wire/pairs.json`), and a model
// the catalog has is not offered again, whether the library knows it is here or the row was registered
// from a file and names no repository.

const BACKSLASH = String.fromCharCode(92);

/** The recommendation for a PC with an 8 GB card, as the library writes it. */
const card8 = PairRecommendationSchema.parse((wire as Record<string, unknown>).card8);

describe('the recommendation as the suggestions of the Models screen', () => {
  it('lists each purpose’s top and alternatives once, in the library’s order', () => {
    const ids = pairSuggestionsOf(card8.lists, []).map((pair) => pair.id);
    expect(ids).toEqual(['gpt-oss-20b', 'qwen3.5-4b', 'qwen3.5-9b', 'qwen3.5-2b']);
  });

  it('offers every pair the recommendation step offers, its "More engines" included (WIN-170)', () => {
    // The demo PC's recommendation has a llama.cpp model under "More engines" only.
    const { lists } = fixturePairs('strata');
    expect(lists.flatMap((list) => engineGroupsOf(list)).length, 'an engine group').toBeGreaterThan(0);
    const step = lists
      .filter((list) => list.purpose === OPENING_PURPOSE)
      .flatMap((list) => [...choicesOf(list), ...engineGroupsOf(list).flatMap((group) => group.pairs)])
      .map((pair) => pair.id);
    const offered = pairSuggestionsOf(lists, []).map((pair) => pair.id);
    expect(offered).toContain('gpt-oss-120b');
    expect(offered).toEqual([...new Set(step)]);
  });

  it('lists no pair the recommendation its link opens leaves out (WIN-250)', () => {
    // Models listed "Qwen3.5 4B" from the "Programmieren" list beside the "Alltag" pairs; the link
    // "Empfehlung für diesen PC" opens on "Alltag", which does not offer it.
    const { lists } = fixturePairs('strata');
    const coding = lists.find((list) => list.purpose === 'coding');
    const general = lists.find((list) => list.purpose === OPENING_PURPOSE);
    const template = coding?.top ?? general?.top;
    if (coding === undefined || general === undefined || template == null) throw new Error('the fixture has both purposes');
    const generalIds = new Set([...choicesOf(general), ...engineGroupsOf(general).flatMap((group) => group.pairs)].map((pair) => pair.id));
    const onlyCoding = { ...coding, alternatives: [...coding.alternatives, { ...template, id: 'coding-only' }] };
    const offered = pairSuggestionsOf([general, onlyCoding], []).map((pair) => pair.id);
    expect(offered).not.toContain('coding-only');
    expect(offered.every((id) => generalIds.has(id))).toBe(true);
  });

  it('leaves out a model the catalog already has, a row registered from a file included', () => {
    // The owner's row: registered from a file the person chose, no repository, a Windows path.
    const registered = {
      file: ['C:', 'models', 'unsloth', 'Qwen3.5-2B-GGUF', 'Qwen3.5-2B-Q4_K_M.gguf'].join(BACKSLASH),
      model_ref: null,
    };
    const downloaded = { file: 'gpt-oss-20b-MXFP4.gguf', model_ref: 'ggml-org/gpt-oss-20b-GGUF' };
    const ids = pairSuggestionsOf(card8.lists, [registered, downloaded]).map((pair) => pair.id);
    expect(ids).toEqual(['qwen3.5-4b', 'qwen3.5-9b']);

    const elsewhere = { file: 'Qwen3.5-2B-Q4_K_M.gguf', model_ref: null };
    const pair = card8.lists[0]?.alternatives.find((candidate) => candidate.id === 'qwen3.5-2b');
    if (pair === undefined) throw new Error('the 8 GB list offers Qwen3.5 2B');
    expect(isHere(pair, [elsewhere]), 'a file of that name in no repository folder is not the model').toBe(false);
    expect(isHere({ ...pair, already_here: 'qwen-key' }, [])).toBe(true);
  });

  it('offers the windows PC the pairs it has not set up, and not the one that runs', async () => {
    const windows = await loadScenario('windows');
    if (windows.dashboard === null) throw new Error('the windows scenario has a dashboard');
    const rows = windows.dashboard.models.models;
    const offered = pairSuggestionsOf(card8.lists, rows).map((pair) => pair.id);
    expect(offered).not.toContain('qwen3.5-2b');
  });
});
