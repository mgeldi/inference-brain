import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { serviceStopped } from '../load';

describe('the_load_step_does_not_wait_for_a_service_that_died', () => {
  it('says a service that answered and is gone, with the dashboard it last showed', async () => {
    const { product, dashboard } = await loadScenario('loading');
    const live = liveStateOf({ connection: 'gone', dashboard, product });

    expect(live.kind).toBe('gone');
    expect(serviceStopped(live, dashboard)).toBe(true);
  });

  it('does not say it while no answer has come yet, which is the wait for the first one', async () => {
    const { product } = await loadScenario('daemon-gone');
    const live = liveStateOf({ connection: 'gone', dashboard: null, product });

    expect(serviceStopped(live, null)).toBe(false);
  });

  it('does not say it for a service that answers', async () => {
    for (const name of ['loading', 'ready', 'failed'] as const) {
      const { product, dashboard } = await loadScenario(name);
      const live = liveStateOf({ connection: 'connected', dashboard, product });

      expect(serviceStopped(live, dashboard), name).toBe(false);
    }
  });
});
