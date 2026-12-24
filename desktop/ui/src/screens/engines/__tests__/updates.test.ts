import { describe, expect, it, vi } from 'vitest';

import type { EngineFacts, EnginesApi } from '../../../api/engines';
import { loadScenario } from '../../../api/fixtureData';
import { engineFacts, withPlatform } from '../../../api/fixtureEngines';
import { LOOK_AFTER_MS, countUpdates } from '../updates';

const NOW = 1_800_000_000_000;

/** The engines of the ready scene: what the last look left, and what a new look would find. */
async function scene(offers: boolean, checkedAgoMs: number) {
  const product = withPlatform((await loadScenario('ready')).product, 'linux');
  const facts = (found: boolean): EngineFacts => engineFacts(product, 'linux', offers, true, false, false, found, { checked_ms: NOW - checkedAgoMs });
  const checkNow = vi.fn(() => Promise.resolve(facts(true)));
  const engines: EnginesApi = { facts: () => Promise.resolve(facts(false)), setOffers: () => Promise.resolve(), checkNow };
  return { engines, product, checkNow };
}

describe('the number of updates at "Engines"', () => {
  it('asks the release feeds when the last look is a day old', async () => {
    const { engines, product, checkNow } = await scene(true, LOOK_AFTER_MS);
    expect(await countUpdates(engines, product, NOW)).toBe(1);
    expect(checkNow).toHaveBeenCalledTimes(1);
  });

  it('counts what the last look found while that is fresh, and asks nobody', async () => {
    const { engines, product, checkNow } = await scene(true, LOOK_AFTER_MS - 1);
    expect(await countUpdates(engines, product, NOW)).toBe(0);
    expect(checkNow).not.toHaveBeenCalled();
  });

  it('never asks while the person has the offers off', async () => {
    const { engines, product, checkNow } = await scene(false, 10 * LOOK_AFTER_MS);
    expect(await countUpdates(engines, product, NOW)).toBe(0);
    expect(checkNow).not.toHaveBeenCalled();
  });
});
