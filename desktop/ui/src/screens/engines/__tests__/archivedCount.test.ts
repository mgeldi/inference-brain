import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { overview, type Build } from '../model';

// An archived card runs nowhere: its data was deleted on purpose. The Engines screen counted it among
// the models of its build all the same ("4 Modelle" beside three live ones).

describe('the models of a build', () => {
  it('leave the archived cards out', async () => {
    const scenario = await loadScenario('archived');
    const view = overview({ product: scenario.product, dashboard: scenario.dashboard, facts: null });
    const llama = view.families
      .flatMap((family) => family.rows)
      .find((row): row is Build => row.kind === 'build' && row.key === 'llama-cpp-b11960');
    // Twelve rows of the catalog name the build, three of them archived (iron-9b, jade-7b, slate-12b).
    expect(llama?.models).toBe(9);
  });
});
