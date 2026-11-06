import { describe, expect, it } from 'vitest';

import type { Dashboard, ProductSnapshot, RuntimeRegistration } from '../../../api';
import type { EngineFacts } from '../../../api/engines';
import { engineFacts, withConfigured, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { overview, type Build, type Missing, type Overview, type Row } from '../model';

// EN4: the tested build beside your own. A family whose every build is the owner's own (`configured`)
// has nothing to update and nothing to repair, and until now no install either: `familyRows` stopped at
// the first build. These tests hold the four decisions of that row — it comes for a family with a pin
// and an older version, it stays away when a build is one Inference Brain installed, when a build
// already has the tested version, and when the engine has no recipe here — and that the row is an
// offer, not a missing engine: the head of the page counts exactly what it counted without it.

/** `?facts=configured&ownstrata=1`: the owner's own Strata 0.1.55, no PolyStrata, one model on it. */
const OWN_STRATA = '0.1.55';

async function loaded(own: boolean): Promise<{ product: ProductSnapshot; dashboard: Dashboard | null }> {
  const scenario = await loadScenario('ready');
  const product = withConfigured(withPlatform(scenario.product, 'linux'), 'configured', own);
  return { product, dashboard: scenario.dashboard };
}

function viewOf(product: ProductSnapshot, dashboard: Dashboard | null, facts: EngineFacts | null = engineFacts(product, 'linux', false)): Overview {
  return overview({ product, dashboard, facts });
}

function rows(view: Overview): readonly Row[] {
  return view.families.flatMap((family) => family.rows);
}

/** The keys of one family's rows, in the order the screen draws them. */
function familyKeys(view: Overview, family: string): string[] {
  const found = view.families.find((entry) => entry.def.id === family);
  return found === undefined ? [] : found.rows.map((row) => row.key);
}

/** The install offer of `backend`, or `null` when the screen offers none. */
function besideOf(view: Overview, backend: string): Missing | null {
  const isBeside = (row: Row): row is Missing => row.kind === 'missing' && row.beside;
  const found = rows(view).find((row) => isBeside(row) && row.backend === backend);
  return found === undefined ? null : (found as Missing);
}

function buildOf(view: Overview, id: string): Build {
  const found = rows(view).find((row) => row.kind === 'build' && row.runtime.id === id);
  if (found?.kind !== 'build') throw new Error(`no build ${id}`);
  return found;
}

/** `product` with its runtime `id` changed. */
function changed(product: ProductSnapshot, id: string, change: Partial<RuntimeRegistration>): ProductSnapshot {
  return { ...product, runtimes: product.runtimes.map((runtime) => (runtime.id === id ? { ...runtime, ...change } : runtime)) };
}

/** `product` with the recipe of `backend` taken away (no install for it on this system). */
function noRecipe(product: ProductSnapshot, backend: string): ProductSnapshot {
  return { ...product, support: product.support.map((entry) => (entry.backend === backend ? { ...entry, install_available: false } : entry)) };
}

describe('the_tested_build_beside_your_own', () => {
  it('is offered for a family of the configuration whose version is not the tested one', async () => {
    const { product, dashboard } = await loaded(true);
    const view = viewOf(product, dashboard);
    const beside = besideOf(view, 'strata');
    expect(beside, 'the offer is there').not.toBeNull();
    expect(beside?.family).toBe('strata');
    expect(beside?.backend).toBe('strata');
    expect(beside?.pinned).toBe('0.9.2');
    expect(beside?.installable).toBe(true);
    // The builds first, the offer after them: the owner's engine keeps its place in its group.
    expect(familyKeys(view, 'strata')).toEqual(['strata', 'missing:strata']);
    expect(buildOf(view, 'strata').runtime.version).toBe(OWN_STRATA);
  });

  it('is not offered for a family with a build Inference Brain installed', async () => {
    const { product, dashboard } = await loaded(true);
    const managed = changed(product, 'strata', { ownership: 'managed' });
    expect(besideOf(viewOf(managed, dashboard), 'strata')).toBeNull();
  });

  it('is not offered when a build of the family already has the tested version', async () => {
    const { product, dashboard } = await loaded(true);
    expect(besideOf(viewOf(changed(product, 'strata', { version: '0.9.2' }), dashboard), 'strata')).toBeNull();
    // The PC whose catalog also names a PolyStrata of the tested version: the version is in the family.
    const { product: plain, dashboard: plainDash } = await loaded(false);
    expect(besideOf(viewOf(plain, plainDash), 'strata')).toBeNull();
  });

  it('is not offered without a recipe, nor in a window whose daemon has no facts', async () => {
    const { product, dashboard } = await loaded(true);
    expect(besideOf(viewOf(noRecipe(product, 'strata'), dashboard), 'strata')).toBeNull();
    expect(besideOf(viewOf(product, dashboard, null), 'strata')).toBeNull();
    // An engine with no installer at all (NInfer) is left alone: its family has builds and no recipe.
    expect(besideOf(viewOf(product, dashboard), 'ninfer')).toBeNull();
  });

  it('counts as an offer, not as a missing engine', async () => {
    const plain = await loaded(false);
    const own = await loaded(true);
    const before = viewOf(plain.product, plain.dashboard);
    const after = viewOf(own.product, own.dashboard);
    // No family that has builds is counted as a missing engine, in either PC.
    expect(after.missing).toEqual(before.missing);
    expect(after.missing).toEqual([]);
    // And the head of the page counts builds: what it says is exactly what the build rows are.
    const builds = rows(after).filter((row): row is Build => row.kind === 'build');
    expect(after.ready).toBe(builds.filter((row) => row.status !== 'broken').length);
    expect(after.needRepair).toBe(builds.filter((row) => row.status === 'broken').length);
    expect(after.updates).toBe(builds.filter((row) => row.update !== null).length);
    expect(after.ready).toBeGreaterThan(0);
    // The rows that are not builds are the offers, and every one of them is an offer beside a family
    // that has builds: Strata (the owner's own, at 0.1.55) and FreeToken (whose build names no version).
    const offers = rows(after).filter((row) => row.kind === 'missing');
    expect(offers.map((row) => row.backend)).toEqual(['strata', 'freetoken']);
    expect(offers.every((row) => row.beside)).toBe(true);
    expect(familyKeys(after, 'strata')).toEqual(['strata', 'missing:strata']);
  });
});
