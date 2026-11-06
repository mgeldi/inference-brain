import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { PINNED, engineFacts } from '../../../api/fixtureEngines';
import { pinnedVersionOf } from '../words';

// S-06: the empty version field of the adopt dialog shows the version this release pins for the engine, as the
// engine facts state it. This is the one place that reads it, for the Engines screen and for the setup wizard
// alike (the wizard once gave the dialog no reader at all and the window fell over; the page-level proof is
// `e2e/wizard-adopt.spec.ts`).

describe('the version the adopt dialog shows for an engine', () => {
  it('is the pin the facts state for that engine, whichever engine it is', async () => {
    const { product } = await loadScenario('empty');
    const facts = engineFacts(product, 'linux', false);
    for (const [backend, pin] of Object.entries(PINNED)) {
      expect(pinnedVersionOf(facts, backend), backend).toBe(pin);
    }
    // Never another engine's: a llama.cpp build number is not a Strata version.
    expect(pinnedVersionOf(facts, 'strata')).not.toMatch(/^b\d+$/);
  });

  it('is absent for an engine the facts do not list, and while there are no facts at all', async () => {
    const { product } = await loadScenario('empty');
    expect(pinnedVersionOf(engineFacts(product, 'linux', false), 'no-such-engine')).toBeNull();
    expect(pinnedVersionOf(null, 'llama-cpp')).toBeNull();
  });
});
