import { describe, expect, it } from 'vitest';

import { loadScenario } from '../api/fixtureData';
import { DEFAULT_PREFS } from './store';
import { canDecide, firstRunTarget, needsSetup, type FirstRunInput } from './firstRun';

async function input(scenario: 'ready' | 'empty', change: Partial<FirstRunInput> = {}): Promise<FirstRunInput> {
  const loaded = await loadScenario(scenario);
  return {
    launchedAtRoot: true,
    pathname: '/',
    prefs: { ...DEFAULT_PREFS, wizard_done: false },
    product: loaded.product,
    modelCount: loaded.dashboard?.models.models.length ?? 0,
    connection: 'connected',
    ...change,
  };
}

describe('first_run_redirects_to_the_wizard_when_not_set_up', () => {
  it('goes to the wizard when nothing is set up and the wizard was never done', async () => {
    expect(firstRunTarget(await input('empty'))).toBe('/wizard');
  });

  it('stays when the wizard was done or put off', async () => {
    const done = { ...DEFAULT_PREFS, wizard_done: true };

    expect(firstRunTarget(await input('empty', { prefs: done }))).toBeNull();
  });

  it('stays on a catalog that has models, wizard or not (an existing install is not sent through setup)', async () => {
    expect(firstRunTarget(await input('ready'))).toBeNull();
  });

  it('stays when the window was opened on a screen, or is on one now', async () => {
    expect(firstRunTarget(await input('empty', { launchedAtRoot: false }))).toBeNull();
    expect(firstRunTarget(await input('empty', { pathname: '/models' }))).toBeNull();
  });

  it('stays when the daemon cannot be asked: silence is not "not set up"', async () => {
    // a set-up catalog, and no daemon to count its models: not "not set up", just not heard
    const { product } = await loadScenario('daemon-gone');

    expect(firstRunTarget(await input('empty', { product, connection: 'gone', modelCount: 0 }))).toBeNull();
    expect(firstRunTarget(await input('empty', { connection: 'unknown' }))).toBeNull();
  });

  it('goes to the wizard with no daemon when the catalog file is not there: a first run starts none', async () => {
    const { product } = await loadScenario('empty');
    const first = await input('empty', { connection: 'gone', modelCount: 0 });

    expect(product.catalog_state.state).toBe('missing');
    expect(firstRunTarget(first)).toBe('/wizard');
    expect(firstRunTarget({ ...first, prefs: { ...DEFAULT_PREFS, wizard_done: true } })).toBeNull();
  });

  it('waits for the preferences and the product before it decides anything', async () => {
    const full = await input('empty');

    expect(canDecide(full)).toBe(true);
    expect(canDecide({ ...full, prefs: null })).toBe(false);
    expect(canDecide({ ...full, product: null })).toBe(false);
    expect(canDecide({ ...full, connection: 'unknown' })).toBe(false);
    expect(firstRunTarget({ ...full, prefs: null })).toBeNull();
  });

  it('counts a missing catalog file, or an empty unconfigured one, as not set up', async () => {
    const empty = await loadScenario('empty');
    const ready = await loadScenario('ready');

    expect(needsSetup(empty.product, 0)).toBe(true);
    expect(needsSetup(ready.product, 8)).toBe(false);
    expect(needsSetup({ ...ready.product, catalog: { ...ready.product.catalog, configured: false } }, 0)).toBe(true);
    expect(needsSetup({ ...ready.product, catalog: { ...ready.product.catalog, configured: false } }, 3)).toBe(false);
  });
});
