import { describe, expect, it } from 'vitest';

import { engineFacts, withConfigured, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import type { ProductSnapshot } from '../../../api/types';
import { overview } from '../model';
import { offersOf, offersState, versionsNote } from '../offers';

// "I toggle it on several backends, nothing happens." The switch of
// the Versions card is the release feeds' opt-in, and its result has to stand in the window: what the
// feeds found, that a check is running, when the last one ended, what the last one refused with, when
// the next one may start, and which engines the switch applies to at all. The card is pure logic here,
// so the states are proved without a browser.

async function scene(platform: 'linux' | 'windows', options: { readonly offers?: boolean; readonly checking?: boolean; readonly feed?: boolean; readonly offersFound?: boolean; readonly configured?: boolean; readonly checkedAtMs?: number | null; readonly retryAtMs?: number | null; readonly refused?: string | null; readonly source?: boolean } = {}) {
  const scenario = await loadScenario('ready');
  const product: ProductSnapshot = withPlatform(scenario.product, platform);
  const runtimes = options.configured === true ? withConfigured(product, 'configured') : product;
  const facts = engineFacts(product, platform, options.offers ?? false, options.feed ?? true, false, false, options.offersFound ?? true);
  const view = overview({ product: runtimes, dashboard: scenario.dashboard, facts });
  const { applies, found } = offersOf(view);
  return {
    view,
    applies,
    found,
    facts,
    state: offersState({
      enabled: facts.offers_enabled,
      checking: options.checking ?? false,
      applies,
      offers: found,
      checkedAtMs: options.checkedAtMs ?? null,
      retryAtMs: options.retryAtMs ?? null,
      refused: options.refused ?? null,
      // Whether the engine of the panel has a source of newer versions; llama.cpp has one.
      source: options.source ?? true,
    }),
  };
}

describe('what the Versions card says of the switch', () => {
  it('names the engines the switch applies to: the ones Inference Brain installed', async () => {
    const off = await scene('linux');
    expect(off.applies).toBeGreaterThan(0);
    expect(off.found).toEqual([]);
    // Off: nothing was asked of the feeds, so the card says nothing of a result.
    expect(off.state).toEqual({ state: 'off' });
  });

  it('shows the offer the feeds found, named with its engine and its version', async () => {
    const on = await scene('linux', { offers: true, checkedAtMs: 1_700_000_000_000 });
    expect(on.found).toEqual([{ family: 'llama', version: 'b6912' }]);
    expect(on.state).toEqual({ state: 'found', offers: [{ family: 'llama', version: 'b6912' }] });
  });

  it('says it is looking while a check is open, and takes the result once it is back', async () => {
    const looking = await scene('linux', { offers: true, checking: true });
    expect(looking.state).toEqual({ state: 'checking' });
    // The moment of the press: the setting the last read left behind is still off, and the card of the
    // person's action says it is looking.
    const fromOff = await scene('linux', { offers: false, checking: true });
    expect(fromOff.state).toEqual({ state: 'checking' });
    const done = await scene('linux', { offers: true, checking: false, checkedAtMs: 1_700_000_000_000 });
    expect(done.state.state).toBe('found');
  });

  it('says there is nothing newer, with the time the feeds were read, when they named nothing', async () => {
    const none = await scene('linux', { offers: true, offersFound: false, checkedAtMs: 1_700_000_000_000 });
    expect(none.applies).toBeGreaterThan(0);
    expect(none.found).toEqual([]);
    expect(none.state).toEqual({ state: 'none', checkedAtMs: 1_700_000_000_000, retryAtMs: null });
  });

  it('says when the next check may start while this hour\u2019s share of them is used up', async () => {
    const spent = await scene('linux', { offers: true, offersFound: false, checkedAtMs: 1_700_000_000_000, retryAtMs: 1_700_003_600_000 });
    expect(spent.state).toEqual({ state: 'none', checkedAtMs: 1_700_000_000_000, retryAtMs: 1_700_003_600_000 });
  });

  it('says that the last check did not answer, and not the time of an older one', async () => {
    const refused = await scene('linux', { offers: true, offersFound: false, checkedAtMs: 1_700_000_000_000, refused: 'api.github.com answered 403' });
    expect(refused.state).toEqual({ state: 'refused', words: 'api.github.com answered 403' });
  });

  it('says that nothing was looked up while no check has written what the feeds say', async () => {
    const never = await scene('linux', { offers: true, offersFound: false, checkedAtMs: null });
    expect(never.state).toEqual({ state: 'never' });
  });

  it('says that nothing is looked up for an engine without a source, and not that nothing newer was found', async () => {
    // The feeds of the product cover llama.cpp only; for every other engine nothing was looked up,
    // so the card must not claim that a check found nothing newer.
    const none = await scene('linux', { offers: true, offersFound: false, source: false, checkedAtMs: 1_700_000_000_000 });
    expect(none.applies).toBeGreaterThan(0);
    expect(none.state).toEqual({ state: 'noSource' });
  });

  it('says the switch applies to no engine here when the PC has none that Inference Brain installed', async () => {
    const configured = await scene('linux', { offers: true, configured: true, checkedAtMs: 1_700_000_000_000 });
    expect(configured.applies).toBe(0);
    expect(configured.state).toEqual({ state: 'noEngines' });
  });

  it('says nothing of a result while the switch is held back with no source of newer versions', async () => {
    const noFeed = await scene('linux', { offers: false, feed: false });
    expect(noFeed.view.offersAvailable).toBe(false);
    expect(noFeed.state).toEqual({ state: 'off' });
  });
});

describe('what the facts say of the checks', () => {
  it('carry when the last check ended, and none while nothing was looked up', async () => {
    const looked = await scene('linux', { offers: true });
    expect(looked.facts.feed).toEqual({ checking: false, checked_ms: 1_700_000_000_000, retry_at_ms: null, refused: null });
    const without = await scene('linux', { offers: true, feed: false });
    expect(without.facts.feed.checked_ms).toBeNull();
  });
});

describe('the systems the card informs about', () => {
  it('shows the Windows sentence on Windows only, and the Linux one on Linux only', () => {
    expect(versionsNote('windows', 'vllm')).toBe('windows');
    expect(versionsNote('linux', 'vllm')).toBe('linux');
    expect(versionsNote('other', 'vllm')).toBeNull();
  });

  it('tells the sentences of vLLM in the panel of vLLM only', () => {
    // The sentences are about vLLM's two routes; in the panel of another engine they would be words
    // about an engine that is not there.
    expect(versionsNote('windows', 'basalt')).toBeNull();
    expect(versionsNote('linux', 'basalt')).toBeNull();
    expect(versionsNote('windows', null)).toBeNull();
  });
});
