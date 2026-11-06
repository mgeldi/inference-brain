import { describe, expect, it } from 'vitest';

import { withExpertCatalog } from '../fixtureExpert';
import { modelPreview, RAW_ARGS } from '../fixtureModelDetail';
import { loadScenario } from '../fixtureData';
import type { KnobEdit } from '../preview';

// Item F6's fixture: the one-time argument change the preview answers for a typed edit. Two rows, the
// two shapes the page has to tell apart. `gale-code-24b` carries the cache precision as raw arguments,
// so a typed cache edit takes them out of the row: `from` has them, `to` does not. `dune-scout-17b` has
// no raw arguments at all, and the preview still reports a lift — `from: []` and `to: []` — which is the
// document behind the dialog that opened with "Before: no arguments / After: no arguments". The page's
// decision on these two shapes is `screens/model-detail/lift.ts` (its own test says what it does).

const KV_EDIT: readonly KnobEdit[] = [{ field: 'kv.k', value: 'f16' }];

/** The preview of `modelKey` with a typed cache edit staged, over the `ready` scenario. */
async function liftOf(modelKey: string) {
  const ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  const product = withExpertCatalog(ready.product, ready.preview, { full: false, sliceOn: true });
  return modelPreview(ready.preview, { modelKey, edits: KV_EDIT, product, dashboard: ready.dashboard, search: '' }).lift_required;
}

describe('the one-time argument change the fixture answers', () => {
  it('names the table the two rows come from', () => {
    expect(RAW_ARGS['gale-code-24b']).toEqual(['--jinja', '-ctk', 'q8_0', '-ctv', 'q8_0']);
    expect(RAW_ARGS['dune-scout-17b']).toEqual([]);
  });

  it('answers a real change for the row that carries the cache precision as raw arguments', async () => {
    const lift = await liftOf('gale-code-24b');

    expect(lift).not.toBeNull();
    expect(lift?.from).toEqual(['--jinja', '-ctk', 'q8_0', '-ctv', 'q8_0']);
    expect(lift?.to).toEqual(['--jinja']);
    expect(lift?.lifted).toEqual(['-ctk q8_0', '-ctv q8_0']);
  });

  it('answers a lift that changes nothing for the row with no raw arguments', async () => {
    const lift = await liftOf('dune-scout-17b');

    expect(lift).not.toBeNull();
    expect(lift?.from).toEqual([]);
    expect(lift?.to).toEqual([]);
    expect(lift?.lifted).toEqual(['-ctk q8_0', '-ctv q8_0']);
  });
});
