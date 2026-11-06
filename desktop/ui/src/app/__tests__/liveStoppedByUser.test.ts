import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import { liveStateOf } from '../liveState';

describe('the_sidebar_says_stopped_for_a_daemon_the_person_stopped', () => {
  it('reads "stopped" when the person stopped the daemon from this window', async () => {
    const { product } = await loadScenario('daemon-gone');

    const live = liveStateOf({ connection: 'gone', dashboard: null, product, stoppedByUser: true });

    expect(live.kind).toBe('gone');
    expect(live.label).toBe('state.stopped');
  });

  it('reads "not answering" for a daemon that went without being asked', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(liveStateOf({ connection: 'gone', dashboard: null, product }).label).toBe('state.gone');
    expect(liveStateOf({ connection: 'gone', dashboard: null, product, stoppedByUser: false }).label).toBe('state.gone');
  });
});
