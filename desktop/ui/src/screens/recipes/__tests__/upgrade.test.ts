import { describe, expect, it } from 'vitest';

import { PairRecommendationSchema, type Pair } from '../../../api/pairs';
import wire from '../../../api/wire/pairs.json';
import { createI18n } from '../../../i18n';
import { downloadWords } from '../../wizard/pairWords';
import { upgradeLabel, upgradeOf } from '../UpgradeAction';

// A Swift row set up before its draft layers shipped is here and usable; the library says what its
// setup would still add (`upgrade`). The card and the page offer it with the bytes of the draft layers
// alone, and the setup's recommendation says those bytes, never the model's 78 GB.

const card8 = PairRecommendationSchema.parse((wire as Record<string, unknown>).card8);
const GIB = 1024 ** 3;

/** The recommendation with its first pair here as `key`, and an upgrade of `bytes` for it. */
function withUpgrade(key: string, bytes: number): { readonly lists: typeof card8.lists; readonly pair: Pair } {
  const first = card8.lists[0]?.top;
  if (first === undefined || first === null) throw new Error('the wire has a top pair');
  const pair: Pair = { ...first, already_here: key, upgrade: { key, download_bytes: bytes, draft_layers: true }, download_bytes: bytes, download_seconds: 420 };
  const lists = card8.lists.map((list, index) => (index === 0 ? { ...list, top: pair } : list));
  return { lists, pair };
}

describe('the upgrade of a model that is here', () => {
  it('is offered on the row it brings up to date, with the bytes it fetches', () => {
    const { lists, pair } = withUpgrade('swift', 4.86 * GIB);
    const row = { key: 'swift', file: `${pair.repo}/${pair.file}`, model_ref: pair.repo };
    const upgrade = upgradeOf(lists, row);
    expect(upgrade).toEqual({ pairId: pair.id, bytes: 4.86 * GIB, draftLayers: true });
    expect(upgradeOf(lists, { ...row, key: 'another' })).toBeNull();
    expect(upgradeOf(card8.lists, row)).toBeNull();
    if (upgrade === null) throw new Error('an upgrade');
    expect(upgradeLabel(createI18n('de'), upgrade)).toMatch(/^Schneller machen \(MTP nachladen · 4,\d\sGB\)$/);
    expect(upgradeLabel(createI18n('en'), upgrade)).toMatch(/^Make it faster \(load MTP · 4\.\d\sGB\)$/);
  });

  it('reads an upgrade of a daemon that does not say whether it adds draft layers as one that does not', () => {
    const old = { key: 'swift', download_bytes: 1 };
    const wireOf = { ...(wire as Record<string, unknown>).card8 as { lists: { top: object }[] } };
    const lists = wireOf.lists.map((list, index) => (index === 0 ? { ...list, top: { ...list.top, upgrade: old } } : list));
    const read = PairRecommendationSchema.parse({ ...wireOf, lists });
    expect(read.lists[0]?.top?.upgrade).toEqual({ ...old, draft_layers: false });
  });

  it('says in the setup what it fetches, not the size of the model', () => {
    const { pair } = withUpgrade('swift', 4.86 * GIB);
    const de = downloadWords(createI18n('de'), pair) ?? '';
    expect(de).toMatch(/^Nur die Entwurfsschichten \(MTP\) · 4,9\sGB · das Modell ist schon auf diesem PC$/);
    expect(de).not.toContain('Keiner');
    expect(downloadWords(createI18n('de'), { ...pair, upgrade: null })).toBe('Keiner · das Modell ist schon auf diesem PC');
  });
});

describe('the download of a pair whose setup also fetches draft layers', () => {
  it('counts them in the size and names them', () => {
    const first = card8.lists[0]?.top;
    if (first === undefined || first === null) throw new Error('the wire has a top pair');
    const pair: Pair = { ...first, already_here: null, upgrade: null, size_bytes: 78 * GIB, download_bytes: 82.9 * GIB, prepare_bytes: 4.9 * GIB, download_seconds: 7120 };
    const de = downloadWords(createI18n('de'), pair) ?? '';
    expect(de).toMatch(/^82,9\sGB, davon 4,9\sGB Entwurfsschichten \(MTP\) für mehr Tempo$/);
    expect(downloadWords(createI18n('en'), pair)).toContain('draft layers (MTP)');
  });
});
