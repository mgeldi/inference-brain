import { beforeEach, describe, expect, it } from 'vitest';

import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { modelPreview } from '../../../api/fixtureModelDetail';
import type { Dashboard } from '../../../api';
import type { CostOption } from '../../../api/costs';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import { createI18n } from '../../../i18n';
import { PRESET_IDS, presetOffer } from '../choices';
import { KNOB } from '../knobs';
import { COST_ID, cardMib, chipTone, fitsUpTo, presetSettings, priceOf } from '../costs';

// The preset cards say **what the preset really sets**, in one or two lines built from the bundle
// `choices.ts` writes for this model's file, and from nothing else: a card that names a knob the
// preset leaves alone is a lie, and the owner's copy says so ("presets do NOT set
// context/thinking/placement"). The chips beside the knobs carry the side memory card's thresholds,
// read off the verdict of the option they price, and a price the daemon cannot give is no number.

let ready: Scenario;
let document: ProfilePreview;
let dashboard: Dashboard;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  document = ready.preview;
  dashboard = ready.dashboard;
});

function preview(modelKey = 'aster-35b-a3b', edits: readonly KnobEdit[] = []): ProfilePreview {
  return modelPreview(document, { modelKey, edits, product: ready.product, dashboard, search: '' });
}

/** One priced option, as the shell answers it: the ready scenario's row, with each part the test
 * names in place of the default. A part named `null` is a part the answer does not give. */
function option(part: Partial<Omit<CostOption, 'id'>> & { id: string }): CostOption {
  const base: CostOption = {
    id: part.id,
    estimate: { weights_mib: 21_913, kv_mib: 4_096, projector_mib: 0, engine_mib: 2_048, other_mib: 0, total_mib: 28_057 },
    verdict: { state: 'fits', free_mib: 32_768 },
    gpu_mib: 28_057,
    weights_gpu_mib: 21_913,
    weights_ram_mib: 0,
    draft_mib: 512,
    spills: false,
    gap: null,
  };
  return { ...base, ...part };
}

describe('the line a preset card states', () => {
  it('names the cache precision and the depth, for a file that carries the MTP head', () => {
    const lines = PRESET_IDS.map((id) => presetSettings(preview(), id, true));
    // Quality keeps the full-precision cache and drafts the least; Speed shares Balanced's cache
    // and drafts the most. The depths are the bundles', not the card's invention.
    expect(lines[0]).toEqual([
      { kind: 'cache', bits: '16', type: 'f16' },
      { kind: 'ahead', depth: 2 },
    ]);
    expect(lines[1]).toEqual([
      { kind: 'cache', bits: '8', type: 'q8_0' },
      { kind: 'ahead', depth: 3 },
    ]);
    expect(lines[2]).toEqual([
      { kind: 'cache', bits: '8', type: 'q8_0' },
      { kind: 'ahead', depth: 5 },
    ]);
  });

  it('says there is no look-ahead for a file that has no head, and for a file the library could not read', () => {
    for (const mtpHead of [false, null]) {
      for (const id of PRESET_IDS) {
        expect(presetSettings(preview(), id, mtpHead)).toEqual([
          { kind: 'cache', bits: id === 'quality' ? '16' : '8', type: id === 'quality' ? 'f16' : 'q8_0' },
          { kind: 'no-ahead' },
        ]);
      }
    }
  });

  it("quotes the engine's own word for a cache type the page has no name for", () => {
    // The page owns no table of cache types: a type the words list does not name is quoted, which
    // is what an engine that declares `turbo3` will ask the card to say.
    const words = presetSettings(preview(), 'quality', true);
    expect(words[0]).toEqual({ kind: 'cache', bits: '16', type: 'f16' });
    // The same card at a type the words list does not carry keeps the type as the word.
    const line = presetSettings(preview(), 'quality', true).map((entry) => (entry.kind === 'cache' ? entry.bits : entry.kind));
    expect(line).toEqual(['16', 'ahead']);
  });

  it('names nothing for a preset this engine cannot take, which is why the card is locked', () => {
    // `cinder-27b-awq` (the scenario's AWQ row) gates the cache knobs: a card of its own would be a
    // claim about knobs the launch does not have.
    const offer = presetOffer(preview('cinder-27b-awq'), 'balanced', null);
    expect(offer.ok).toBe(false);
    expect(presetSettings(preview('cinder-27b-awq'), 'balanced', null)).toEqual([]);
  });

  it('is built from the bundle the preset is, and from no text of the card', () => {
    for (const id of PRESET_IDS) {
      const offer = presetOffer(preview(), id, true);
      if (!offer.ok) throw new Error(`the row takes ${id}`);
      const stated = new Map(offer.edits.map((edit) => [edit.field, edit.value]));
      const line = presetSettings(preview(), id, true);
      expect(line.map((entry) => entry.kind)).toEqual(['cache', 'ahead']);
      for (const entry of line) {
        if (entry.kind === 'cache') expect(stated.get(KNOB.kvK)).toBe(entry.type);
        if (entry.kind === 'ahead') expect(stated.get(KNOB.speculativeDepth)).toBe(String(entry.depth));
      }
      // A preset states no memory, no thinking and no placement: those words live in the shared line.
      expect(offer.edits.map((edit) => edit.field)).not.toContain(KNOB.context);
      expect(offer.edits.map((edit) => edit.field)).not.toContain(KNOB.reasoningMode);
      expect(offer.edits.map((edit) => edit.field)).not.toContain(KNOB.placementMode);
    }
  });
});

describe('the tone of a cost chip', () => {
  it("is the side memory card's thresholds, read off the option's own verdict", () => {
    expect(chipTone(option({ id: 'x', verdict: { state: 'fits', free_mib: 4_000 } }))).toBe('neutral');
    expect(chipTone(option({ id: 'x', verdict: { state: 'tight', free_mib: 400 } }))).toBe('tight');
    expect(chipTone(option({ id: 'x', verdict: { state: 'nofit', shortfall_mib: 1_400 } }))).toBe('nofit');
  });

  it('is quiet for a launch that leaves weights in system memory, which has no verdict to carry', () => {
    expect(
      chipTone(
        option({
          id: 'place:experts',
          verdict: { state: 'unknown' },
          spills: true,
          estimate: { weights_mib: null, kv_mib: 4_096, projector_mib: 0, engine_mib: 2_048, other_mib: 0, total_mib: null },
        }),
      ),
    ).toBe('neutral');
    expect(chipTone(option({ id: 'x', verdict: { state: 'unknown' } }))).toBe('unknown');
    // While the price is on its way there is no tone, and no number.
    expect(chipTone(null)).toBe('unknown');
    expect(chipTone(undefined)).toBe('unknown');
  });
});

describe('the price of an option', () => {
  it('is the figure the answer carries, in MiB, for the part the control asks about', () => {
    const priced = option({ id: 'kv:f16' });
    expect(priceOf(priced, 'cache')).toEqual({ mib: 4_096, gap: null });
    expect(priceOf(priced, 'gpu')).toEqual({ mib: 28_057, gap: null });
    expect(priceOf(priced, 'weightsRam')).toEqual({ mib: 0, gap: null });
    expect(priceOf(priced, 'draft')).toEqual({ mib: 512, gap: null });
  });

  it('is no number and the reason, for an option the estimate cannot price', () => {
    const unpriced = option({
      id: 'place:layers',
      gpu_mib: null,
      weights_gpu_mib: null,
      weights_ram_mib: null,
      gap: { state: 'weights_unpriced' },
    });
    expect(priceOf(unpriced, 'weightsGpu')).toEqual({ mib: null, gap: 'weights_unpriced' });
    expect(priceOf(unpriced, 'gpu')).toEqual({ mib: null, gap: 'weights_unpriced' });
    // A cache the estimate cannot size says so, and is never counted as f16.
    const cache = option({
      id: 'kv:q9_9',
      estimate: { weights_mib: 21_913, kv_mib: null, projector_mib: 0, engine_mib: 2_048, other_mib: 0, total_mib: null },
      gpu_mib: null,
      gap: { state: 'cache_unpriced' },
    });
    expect(priceOf(cache, 'cache')).toEqual({ mib: null, gap: 'cache_unpriced' });
    // No answer yet: no number, and no reason to show.
    expect(priceOf(null, 'cache')).toEqual({ mib: null, gap: null });
  });
});

describe('the largest memory the card holds', () => {
  const stops = [4_096, 8_192, 16_384, 32_768, 65_536, 131_072, 204_800, 262_144];

  it('grows out of one estimate, because the cache grows linearly with the context', () => {
    // 28,057 MiB at 131,072 tokens on a 32 GiB card: the cache is 4,096 MiB of it, 32 KiB a token.
    const priced = option({ id: 'ctx:131072' });
    // The fixed part (23,961 MiB) plus 32 KiB a token: 200K costs 30,361 MiB and fits a card of
    // 31,000, 256K costs 32,153 and does not.
    expect(fitsUpTo(priced, 131_072, stops, 31_000)).toBe(204_800);
    // A card that holds the whole ladder answers the last stop of it.
    expect(fitsUpTo(priced, 131_072, stops, 32_768)).toBe(262_144);
  });

  it('names no stop when the parts it cannot weigh decide the answer', () => {
    const priced = option({ id: 'x', estimate: { weights_mib: null, kv_mib: null, projector_mib: null, engine_mib: 0, other_mib: 0, total_mib: null } });
    expect(fitsUpTo(priced, 131_072, stops, 32_768)).toBeNull();
    expect(fitsUpTo(priced, 131_072, stops, null)).toBeNull();
    expect(fitsUpTo(null, 131_072, stops, 32_768)).toBeNull();
    // A launch that fits no stop of the ladder at all names none: the page says "at most less than
    // the smallest", not a stop it did not clear.
    const over = option({ id: 'x', estimate: { weights_mib: 40_000, kv_mib: 4_096, projector_mib: 0, engine_mib: 2_048, other_mib: 0, total_mib: 46_144 } });
    expect(fitsUpTo(over, 131_072, stops, 32_768)).toBeNull();
  });

  it('is the card of the answer it was given, not a figure of the page', () => {
    expect(cardMib(document)).toBe(32_768);
    expect(cardMib(null)).toBeNull();
  });
});

describe('the ids the page asks its prices by', () => {
  it('name the option, so one answer can be read by every control', () => {
    expect(COST_ID.preset('quality')).toBe('preset:quality');
    expect(COST_ID.kv('q8_0')).toBe('kv:q8_0');
    expect(COST_ID.placement('experts')).toBe('place:experts');
    expect(COST_ID.layers(12)).toBe('place:layers:12');
    expect(COST_ID.speculative('mtp')).toBe('spec:mtp');
    expect(COST_ID.depth(4)).toBe('spec:depth:4');
    expect(COST_ID.context(131_072)).toBe('ctx:131072');
  });
});

describe('the words of the cards and the chips, in both languages', () => {
  const en = createI18n('en');
  const de = createI18n('de');

  it('states what a preset sets, as one line of middot-separated parts', () => {
    // The keys exist in both catalogs, and the German of the two is the mockup's.
    for (const i18n of [en, de]) {
      expect(i18n.t('modelDetail.preset.cacheBits', { bits: '16' })).toContain('16');
      expect(i18n.t('modelDetail.preset.ahead', { depth: '3' })).toContain('3');
      expect(i18n.t('modelDetail.preset.noAhead')).not.toBe('modelDetail.preset.noAhead');
    }
    expect(en.t('modelDetail.preset.noAhead')).toBe('no look-ahead');
    expect(de.t('modelDetail.preset.noAhead')).toBe('ohne Vorausschreiben');
  });

  it('says what is shared, and what a price of nothing means', () => {
    expect(en.t('modelDetail.preset.shared', { context: '128K', thinking: 'Short', placement: 'Auto-Fit' })).toContain('128K');
    expect(de.t('modelDetail.preset.shared', { context: '128K', thinking: 'Kurz', placement: 'Auto-Fit' })).toContain('128K');
    expect(en.t('modelDetail.price.unavailable')).toBe('not offered');
    expect(de.t('modelDetail.price.unavailable')).toBe('nicht angeboten');
    expect(en.t('modelDetail.price.gap.weights_unpriced')).toContain('layer');
    expect(de.t('modelDetail.price.gap.weights_unpriced')).toContain('Ebene');
  });
});
