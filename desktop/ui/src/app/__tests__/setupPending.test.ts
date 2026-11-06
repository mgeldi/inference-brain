import { describe, expect, it } from 'vitest';

import type { ProductSnapshot } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import { createI18n } from '../../i18n';
import { headOf } from '../../screens/home/headModel';
import { factsOf, resumeStep } from '../../screens/wizard/steps';
import { firstRunTarget } from '../firstRun';
import { bannerOf, liveStateOf, setupPending } from '../liveState';
import { DEFAULT_PREFS } from '../store';

/** A machine part way through the setup: the engine is in a catalog that is there, no model yet. */
async function engineOnly(): Promise<ProductSnapshot> {
  const { product } = await loadScenario('ready');
  return {
    ...product,
    catalog_state: { state: 'present' },
    catalog: { ...product.catalog, toml: '', settings: {}, models: [], configured: false },
  };
}

describe('a_setup_that_is_pending_is_not_a_daemon_that_is_missing', () => {
  it('is pending with no catalog file and with a catalog that holds no model, and not otherwise', async () => {
    expect(setupPending(null)).toBe(false);
    expect(setupPending((await loadScenario('empty')).product)).toBe(true);
    expect(setupPending(await engineOnly())).toBe(true);
    expect(setupPending((await loadScenario('ready')).product)).toBe(false);
  });

  it('shows no banner for it, at any step, and still shows one for a daemon that should be there', async () => {
    const product = await engineOnly();

    expect(bannerOf('gone', product)).toBeNull();
    expect(bannerOf('lost', product)).toBeNull();
    expect(bannerOf('gone', (await loadScenario('daemon-gone')).product)).toBe('gone');
  });

  it('says "not set up" and not "not answering" when no daemon runs for a pending setup', async () => {
    const product = await engineOnly();

    expect(liveStateOf({ connection: 'gone', dashboard: null, product }).kind).toBe('none');
    expect(liveStateOf({ connection: 'gone', dashboard: null, product: (await loadScenario('empty')).product }).kind).toBe('none');
    expect(liveStateOf({ connection: 'gone', dashboard: null, product: (await loadScenario('daemon-gone')).product }).kind).toBe('gone');
  });

  it('opens the wizard at the launch with no daemon when the catalog holds no model', async () => {
    const product = await engineOnly();
    const input = { launchedAtRoot: true, pathname: '/', prefs: { ...DEFAULT_PREFS, wizard_done: false }, product, modelCount: 0, connection: 'gone' as const };

    expect(firstRunTarget(input)).toBe('/wizard');
    expect(firstRunTarget({ ...input, product: (await loadScenario('daemon-gone')).product })).toBeNull();
  });

  it('offers the setup, not a start of the service, in the head of the start page', async () => {
    const i18n = createI18n('en');
    const product = await engineOnly();
    const live = liveStateOf({ connection: 'gone', dashboard: null, product });
    const head = headOf({ live, dashboard: null, product, daemonStopped: false, nowMs: 0 }, i18n);

    expect(head.label).toBe('Not set up yet');
    expect(head.actions).toEqual(['setUp']);
    expect(head.primary).toBe('setUp');
    const gone = await loadScenario('daemon-gone');
    const goneLive = liveStateOf({ connection: 'gone', dashboard: null, product: gone.product });
    expect(headOf({ live: goneLive, dashboard: null, product: gone.product, daemonStopped: false, nowMs: 0 }, i18n).actions).toEqual(['startAgain']);
    const empty = await loadScenario('empty');
    const emptyLive = liveStateOf({ connection: 'connected', dashboard: empty.dashboard, product: empty.product });
    expect(headOf({ live: emptyLive, dashboard: empty.dashboard, product: empty.product, daemonStopped: false, nowMs: 0 }, i18n).actions).toEqual([]);
  });
});

describe('an_engine_is_one_only_when_the_catalog_that_holds_it_is_there', () => {
  it('resumes at the first step when the runtimes are recorded and the catalog file is not there', async () => {
    const { product } = await loadScenario('ready');
    const lost: ProductSnapshot = {
      ...product,
      catalog_state: { state: 'missing', path: product.paths.catalog },
      catalog: { ...product.catalog, toml: '', settings: {}, models: [], configured: false },
    };

    expect(product.runtimes.length).toBeGreaterThan(0);
    expect(factsOf({ product: lost, dashboard: null, connection: 'gone' }).engine).toBe(false);
    expect(resumeStep(factsOf({ product: lost, dashboard: null, connection: 'gone' }))).toBe('check');
  });

  it('resumes at the model step once the engine is in a catalog that is there', async () => {
    const product = await engineOnly();

    expect(factsOf({ product, dashboard: null, connection: 'gone' }).engine).toBe(true);
    expect(resumeStep(factsOf({ product, dashboard: null, connection: 'gone' }))).toBe('model');
  });
});
