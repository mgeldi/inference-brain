import { beforeEach, describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import type { Dashboard, ProductSnapshot } from '../../../api';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import { KNOB } from '../../model-detail/knobs';
import { previewOf, reachOffered, ropeOf, stating, withReach } from '../../model-detail/__tests__/reachFixtures';
import { computeWays } from '../ways';

// "Less memory" of a refused start, over a row that runs extended: the stops are the ones the model
// page offers (512K is one of them, though the ladder alone ends at 256K), and a memory below the
// trained length is asked for, and saved, without the rope fields of the extension it no longer needs.

const K = 1024;
let dashboard: Dashboard;
let product: ProductSnapshot;

beforeEach(async () => {
  const ready = await loadScenario('ready');
  if (ready.dashboard === null) throw new Error('the ready scenario has no dashboard');
  dashboard = ready.dashboard;
  product = ready.product;
});

/** A row of 1M with the rope words of an extension (YaRN x4); only memories up to `fitsUpTo` fit the card. */
function previewer(fitsUpTo: number) {
  const asked: { readonly edits: readonly KnobEdit[]; readonly unset: readonly string[] }[] = [];
  const saved = stating(withReach(previewOf('strata'), reachOffered('engine', 'managed'), 1024 * K, 1024 * K), ropeOf('4'));
  return {
    asked,
    api: {
      preview: (_key: string, edits: readonly KnobEdit[], _reader?: unknown, unset: readonly string[] = []): Promise<ProfilePreview> => {
        if (edits.length === 0) return Promise.resolve(saved);
        asked.push({ edits, unset });
        const tokens = Number(edits.find((edit) => edit.field === KNOB.context)?.value);
        const verdict = tokens <= fitsUpTo ? ({ state: 'fits', free_mib: 30_000 } as const) : ({ state: 'nofit', shortfall_mib: 5_000 } as const);
        return Promise.resolve({ ...saved, verdict, estimate: { ...saved.estimate, total_mib: 20_000 } });
      },
    },
  };
}

const input = () => ({
  modelKey: 'aster-35b-a3b',
  facts: { model: 'aster-35b-a3b', estimate_mib: 40_000, available_mib: 26_624, weights_mib: 21_913, vram_total_mib: 32_768, ram_total_mib: 94_208, engine_holds_mib: null },
  product,
  row: dashboard.models.models.find((candidate) => candidate.key === 'aster-35b-a3b') ?? null,
});

describe('less memory for a row that runs extended', () => {
  it('lowers 1M to 512K, a stop the ladder alone does not have, at the factor of that stop and with nothing taken out', async () => {
    const { api, asked } = previewer(512 * K);
    const ways = await computeWays(api, input());
    expect(ways.less).toMatchObject({ state: 'open', tokens: 512 * K, current: 1024 * K });
    expect(asked[0]?.edits.find((edit) => edit.field === 'rope.scale')?.value).toBe('2');
    expect(asked[0]?.unset).toEqual([]);
  });

  it('lowers it below the trained length without the rope fields of the extension', async () => {
    const { api, asked } = previewer(128 * K);
    const ways = await computeWays(api, input());
    expect(ways.less).toMatchObject({ state: 'open', tokens: 128 * K });
    const last = asked.at(-1);
    expect(last?.unset).toEqual(['rope.scaling', 'rope.scale', 'rope.original_context']);
    expect(last?.edits.map((edit) => edit.field)).toEqual([KNOB.context]);
    if (ways.less.state === 'open') expect(JSON.stringify(ways.less.edit.fields)).toContain('"context":131072');
  });
});
