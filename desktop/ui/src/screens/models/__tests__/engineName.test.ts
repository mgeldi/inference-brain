import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { SCENARIO_NAMES } from '../../../api/fixtureOptions';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { rowEngineName } from '../../engines/words';
import { buildItems } from '../items';
import { engineOf, tagsOf } from '../words';

// The daemon serves the catalog's `backend`, which a row the setup writes states as the kind's id
// (`strata`, `llama-cpp`). The fixtures served display names there, so the installed app showed the
// raw ids on its cards while every fixture showed "Strata" and "llama.cpp".

const en = createI18n('en');

describe('the engine a model card names', () => {
  it('is the name of the row’s backend kind, never the id the catalog writes', () => {
    const row = (kind: string, backend = kind) => ({ backend, backend_kind: kind, engine_family: kind });
    expect(rowEngineName(en, row('strata'))).toBe('Strata');
    expect(rowEngineName(en, row('llama-cpp'))).toBe('llama.cpp');
    expect(rowEngineName(en, row('polystrata'))).toBe('PolyStrata');
    expect(rowEngineName(en, row('vllm'))).toBe('vLLM');
    expect(rowEngineName(en, row('basalt'))).toBe('Basalt');
    // A kind this build has no name for keeps the catalog's own label.
    expect(rowEngineName(en, row('future-engine', 'Future Engine'))).toBe('Future Engine');
  });

  it('serves the kind’s id in every scenario, as the daemon does, and the cards name it', async () => {
    for (const name of SCENARIO_NAMES) {
      const loaded = await loadScenario(name);
      if (loaded.dashboard === null) continue;
      const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
      for (const item of buildItems({ dashboard: loaded.dashboard, product: loaded.product, live })) {
        expect(item.row.backend, `${name}: ${item.key}`).toBe(item.row.backend_kind);
        expect(tagsOf(item, en, true).map((tag) => (typeof tag === 'string' ? tag : tag.label))).toContain(engineOf(item, en));
        expect(engineOf(item, en), `${name}: ${item.key}`).not.toBe(item.row.backend_kind);
      }
    }
  });
});
