import { afterEach, describe, expect, it } from 'vitest';

import { applyAction } from '../fixtureActions';
import { createFixtureApi, type FixtureApi } from '../fixtureApi';
import { loadScenario } from '../fixtureData';
import { unknownDefault, withDefaultSettings, withSavedDefaults, withoutDefault } from '../fixtureDefaults';
import { parseFixtureOptions } from '../fixtureOptions';

// The default model, the fallback model and the models folder in the fixture build: the saved
// catalog carries them, a save or "Set as default" changes them, and the dashboard follows as the
// daemon's does once it has reloaded the catalog.

let api: FixtureApi | null = null;

afterEach(() => {
  api?.fixture.dispose();
  api = null;
});

async function open(query: string): Promise<FixtureApi> {
  api = await createFixtureApi(parseFixtureOptions(query));
  return api;
}

async function ended(fixture: FixtureApi, id: string) {
  return (await fixture.productSnapshot()).jobs.find((candidate) => candidate.id === id);
}

describe('the settings a scenario starts with', () => {
  it('state the default, the fallback and the folder the dashboard and the paths already state', async () => {
    const { product, dashboard } = await loadScenario('ready');
    const seeded = withDefaultSettings(product, dashboard);

    expect(seeded.catalog.settings).toMatchObject({ default_model: 'strata-swift-1-5-iq3-s', fallback_model: 'gale-code-24b', model_dir: '~/.local/share/inference-brain/models', default_port: 8081 });
  });

  it('leave a setting the catalog already has as it is, and name no fallback that is the default itself', async () => {
    const { product, dashboard } = await loadScenario('ready');
    if (dashboard === null) throw new Error('the ready scenario has a dashboard');
    const own = { ...product, catalog: { ...product.catalog, settings: { default_model: 'halo-e4b' } } };
    const same = { ...dashboard, status: { ...dashboard.status, fallback_model: dashboard.models.default_model } };

    expect(withDefaultSettings(own, dashboard).catalog.settings.default_model).toBe('halo-e4b');
    expect(withDefaultSettings(product, same).catalog.settings).not.toHaveProperty('fallback_model');
  });
});

describe('the dashboard after a save', () => {
  it('serves the saved default, and the default again as the fallback when none is named', async () => {
    const { dashboard } = await loadScenario('ready');
    if (dashboard === null) throw new Error('the ready scenario has a dashboard');

    const saved = withSavedDefaults(dashboard, { default_model: 'halo-e4b', fallback_model: 'gale-code-24b' });
    expect([saved.models.default_model, saved.status.fallback_model]).toEqual(['halo-e4b', 'gale-code-24b']);
    const none = withSavedDefaults(dashboard, { default_model: 'halo-e4b' });
    expect([none.models.default_model, none.status.fallback_model]).toEqual(['halo-e4b', 'halo-e4b']);
  });

  it('refuses a name no row has, in the words of the daemon', async () => {
    const { product } = await loadScenario('ready');

    expect(unknownDefault(product, { default_model: 'absent' })).toBe('unknown model: absent');
    expect(unknownDefault(product, { fallback_model: 'absent' })).toBe('unknown model: absent');
    expect(unknownDefault(product, { default_model: 'halo-e4b', fallback_model: null, model_dir: '/x' })).toBeNull();
    expect(unknownDefault(product, 'not an object')).toBeNull();
  });

  it('moves the default of a removed model to the first one left', () => {
    expect(withoutDefault({ default_model: 'a', port: 1 }, 'a', ['b', 'c'])).toEqual({ port: 1, default_model: 'b' });
    expect(withoutDefault({ default_model: 'a' }, 'a', [])).toEqual({});
    expect(withoutDefault({ default_model: 'a' }, 'x', ['b'])).toEqual({ default_model: 'a' });
  });
});

describe('set_default_model', () => {
  it('writes default_model of the saved catalog, and refuses a key the catalog does not have', async () => {
    const { product } = await loadScenario('ready');

    const done = applyAction(product, { action: 'set_default_model', key: 'halo-e4b' });
    expect(done.error).toBeNull();
    expect(done.result).toEqual({ default_model: 'halo-e4b' });
    expect(done.product.catalog.settings.default_model).toBe('halo-e4b');
    const refused = applyAction(product, { action: 'set_default_model', key: 'absent' });
    expect(refused.error).toBe('model `absent` is not registered');
    expect(refused.product).toBe(product);
  });
});

describe('the fixture API', () => {
  it('a saved default and fallback reach the product snapshot and the dashboard', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'save_settings', settings: { default_model: 'halo-e4b', fallback_model: 'dune-scout-17b' } });

    expect((await ended(fixture, id))?.status).toBe('succeeded');
    expect((await fixture.productSnapshot()).catalog.settings).toMatchObject({ default_model: 'halo-e4b', fallback_model: 'dune-scout-17b' });
    const dashboard = await fixture.dashboard();
    expect([dashboard.models.default_model, dashboard.status.fallback_model]).toEqual(['halo-e4b', 'dune-scout-17b']);
  });

  it('"None" for the fallback takes the key out, and the default model stands in', async () => {
    const fixture = await open('?scenario=ready');
    await fixture.dispatch({ action: 'save_settings', settings: { fallback_model: null } });

    expect((await fixture.productSnapshot()).catalog.settings).not.toHaveProperty('fallback_model');
    expect((await fixture.dashboard()).status.fallback_model).toBe('strata-swift-1-5-iq3-s');
  });

  it('set_default_model moves the default of both', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'set_default_model', key: 'halo-e4b' });

    expect((await ended(fixture, id))?.status).toBe('succeeded');
    expect((await fixture.productSnapshot()).catalog.settings.default_model).toBe('halo-e4b');
    expect((await fixture.dashboard()).models.default_model).toBe('halo-e4b');
  });

  it('a name no row has fails the job in words, and changes nothing', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'save_settings', settings: { default_model: 'absent' } });

    const job = await ended(fixture, id);
    expect([job?.status, job?.error]).toEqual(['failed', 'unknown model: absent']);
    expect((await fixture.productSnapshot()).catalog.settings.default_model).toBe('strata-swift-1-5-iq3-s');
    expect((await fixture.dashboard()).models.default_model).toBe('strata-swift-1-5-iq3-s');
  });

  it('removing the default model moves the default in the saved catalog as well', async () => {
    const fixture = await open('?scenario=ready');
    await fixture.dispatch({ action: 'remove_model', key: 'strata-swift-1-5-iq3-s', delete_artifact: false });

    const first = (await fixture.productSnapshot()).catalog.models[0]?.key;
    expect(first).toBeDefined();
    expect((await fixture.productSnapshot()).catalog.settings.default_model).toBe(first);
    expect((await fixture.dashboard()).models.default_model).toBe(first);
  });
});
