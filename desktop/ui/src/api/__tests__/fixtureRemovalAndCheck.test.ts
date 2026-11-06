import { afterEach, describe, expect, it } from 'vitest';

import { createFixtureApi, type FixtureApi } from '../fixtureApi';
import { parseFixtureOptions } from '../fixtureOptions';
import { withoutRemoved } from '../fixtureModelRemoval';
import { loadScenario } from '../fixtureData';

// The two actions the fixture build answers for the Models and Settings screens: a removal that succeeds and
// leaves the served list without the row, and a configuration check that stores its report in the snapshot.

let api: FixtureApi | null = null;

afterEach(() => {
  api?.fixture.dispose();
  api = null;
});

async function open(query: string): Promise<FixtureApi> {
  api = await createFixtureApi(parseFixtureOptions(query));
  return api;
}

describe('removing a model', () => {
  it('ends in a job that succeeded, and the served list no longer holds the row', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'remove_model', key: 'borealis-27b', delete_artifact: true });

    const job = (await fixture.productSnapshot()).jobs.find((candidate) => candidate.id === id);
    expect(job?.status).toBe('succeeded');
    expect(job?.result).toEqual({ removed: 'borealis-27b', artifact_deleted: true });
    const keys = (await fixture.dashboard()).models.models.map((row) => row.key);
    expect(keys).toHaveLength(7);
    expect(keys).not.toContain('borealis-27b');
  });

  it('fails the job, as the catalog does, for a model that is not in it', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'remove_model', key: 'nope', delete_artifact: false });

    const job = (await fixture.productSnapshot()).jobs.find((candidate) => candidate.id === id);
    expect(job?.status).toBe('failed');
    expect(job?.error).toBe('model `nope` is not registered');
    expect((await fixture.dashboard()).models.models).toHaveLength(8);
  });

  it('moves the default to the first model left when the default goes', async () => {
    const { dashboard } = await loadScenario('ready');
    if (dashboard === null) throw new Error('the ready scenario has a dashboard');
    const gone = withoutRemoved(dashboard, new Set([dashboard.models.default_model]));
    expect(gone.models.models.find((row) => row.key === dashboard.models.default_model)).toBeUndefined();
    expect(gone.models.default_model).toBe(gone.models.models[0]?.key);
  });
});

describe('checking the configuration', () => {
  it('stores a report of two rows that are fine and one that needs a fix, and ends the job with its words', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'preflight', model: null, strict: false });

    const product = await fixture.productSnapshot();
    expect(product.doctor?.checks.map((check) => check.passed)).toEqual([true, true, false]);
    const job = product.jobs.find((candidate) => candidate.id === id);
    expect(job?.status).toBe('failed');
    expect(job?.error).toBe(product.doctor?.output);
  });
});
