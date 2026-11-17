import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { asEngineRow } from '../../../api/fixtureEngine';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { buildItems, type ModelItem } from '../items';
import { tagsOf } from '../words';

// An Edge0 model that reads images carries the tag "Images" in the Models list, like any other engine's:
// the tag is the daemon's word that the row's launch reads images (`vision` of the row), nothing of the engine.

const en = createI18n('en');
const de = createI18n('de');

async function edge0Item(vision: boolean | null): Promise<ModelItem> {
  const loaded = await loadScenario('ready');
  if (loaded.dashboard === null) throw new Error('the ready scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  const found = buildItems({ dashboard: loaded.dashboard, product: loaded.product, live }).find((item) => item.key === 'aster-35b-a3b');
  if (found === undefined) throw new Error('the ready scenario has aster');
  return { ...found, row: { ...asEngineRow(found.row, 'edge0'), vision } };
}

describe('the tags of an Edge0 row', () => {
  it('has "Images" where the launch reads images, in both languages, in the simple and in the expert card', async () => {
    const on = await edge0Item(true);
    expect(tagsOf(on, en)).toContain('Images');
    expect(tagsOf(on, de)).toContain('Bilder');
    expect(tagsOf(on, en, true)).toContain('Images');
    expect(tagsOf(on, en)).toContain('Edge0');
  });

  it('has none where images are off, or where the launch says nothing', async () => {
    expect(tagsOf(await edge0Item(false), en)).not.toContain('Images');
    expect(tagsOf(await edge0Item(null), en)).not.toContain('Images');
  });
});
