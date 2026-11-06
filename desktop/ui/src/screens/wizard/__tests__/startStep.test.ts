import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import type { ScenarioName } from '../../../api/fixtureOptions';
import { START_WAIT_MS, startStepOf, stateKnown, type StartInput } from '../startStep';

async function input(name: ScenarioName, change: Partial<StartInput> = {}): Promise<StartInput> {
  const scenario = await loadScenario(name);
  return { product: scenario.product, dashboard: scenario.dashboard, connection: scenario.connection, ...change };
}

describe('the_wizard_opens_on_a_first_run_without_a_daemon', () => {
  it('opens at the first step when there is no daemon, no dashboard and no catalog yet', async () => {
    const first = await input('empty', { dashboard: null, connection: 'gone' });

    expect(first.product?.catalog_state.state).toBe('missing');
    expect(stateKnown(first)).toBe(true);
    expect(startStepOf(first, false)).toBe('check');
  });

  it('reads a later step from the product when a catalog exists but the daemon is not running', async () => {
    const present = await input('daemon-gone');

    expect(present.connection).toBe('gone');
    expect(present.dashboard).toBeNull();
    expect(startStepOf(present, false)).toBe('memory');
  });

  it('still opens straight away on a daemon that answers', async () => {
    expect(startStepOf(await input('empty'), false)).toBe('check');
    expect(startStepOf(await input('ready'), false)).toBe('done');
  });
});

describe('the_wizard_never_waits_forever', () => {
  it('places a pending setup by the product alone, whatever the daemon says', async () => {
    for (const connection of ['unknown', 'lost', 'gone'] as const) {
      const pending = await input('empty', { dashboard: null, connection });

      expect(stateKnown(pending), connection).toBe(true);
      expect(startStepOf(pending, false), connection).toBe('check');
    }
  });

  it('waits while the state of a set-up machine is only slow to arrive, and then opens at what the product says', async () => {
    for (const connection of ['unknown', 'lost'] as const) {
      const slow = await input('daemon-gone', { connection });

      expect(stateKnown(slow), connection).toBe(false);
      expect(startStepOf(slow, false), connection).toBeNull();
      expect(startStepOf(slow, true), connection).toBe('memory');
    }
  });

  it('cannot place anyone without the product, however long it waits', () => {
    expect(startStepOf({ product: null, dashboard: null, connection: 'gone' }, true)).toBeNull();
  });

  it('waits a bounded, short time', () => {
    expect(START_WAIT_MS).toBeGreaterThan(0);
    expect(START_WAIT_MS).toBeLessThanOrEqual(5000);
  });
});
