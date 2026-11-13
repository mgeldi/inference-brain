import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { buildItems } from '../items';

// The board a Windows PC serves while a model runs (`windows`): `nvidia-smi` under WDDM names the
// engine's process and no memory of it. The installed app showed every card of such a PC grey and
// "not rated"; the daemon judges the rows against the card the running model gives back, and the
// window draws the verdicts and the bars it served.

async function windowsItems() {
  const loaded = await loadScenario('windows');
  if (loaded.dashboard === null) throw new Error('the windows scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  return { dashboard: loaded.dashboard, items: buildItems({ dashboard: loaded.dashboard, product: loaded.product, live }) };
}

describe('a model that runs on a board that attributes no memory to it', () => {
  it('serves the budget of the free card and the share the daemon attributed, and names no holding', async () => {
    const { dashboard } = await windowsItems();
    expect(dashboard.gpu?.model_pid).not.toBeNull();
    expect(dashboard.gpu?.model_memory_mib).toBeNull();
    // What is free, plus the share the running launch's load took (`gpu::model_share`), which a
    // switch gives back.
    expect(dashboard.models.fit_machine?.gpu_budget_mib).toBe((dashboard.gpu?.memory_free_mib ?? 0) + 28_500);
    expect(dashboard.models.fit_machine?.gpu_held_by_model_mib).toBeNull();
  });

  it('leaves no row with a size and a resident or pack engine unrated, the running one first', async () => {
    const { dashboard, items } = await windowsItems();
    const running = items.find((item) => item.key === dashboard.status.model);
    expect(running?.fit.kind).not.toBe('unknown');
    const llama = items.filter((item) => item.row.backend_kind === 'llama-cpp' && item.row.artifact_bytes !== null);
    expect(llama.length).toBeGreaterThan(0);
    for (const item of llama) expect(item.fit.kind, item.key).not.toBe('unknown');
  });
});
