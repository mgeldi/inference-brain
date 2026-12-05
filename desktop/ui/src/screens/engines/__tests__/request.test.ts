import { describe, expect, it } from 'vitest';

import type { Dashboard, ProductSnapshot, RuntimeRegistration } from '../../../api';
import { engineFacts, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { overview, type Build, type Missing, type Overview, type Row } from '../model';
import { requestOf } from '../request';

// The registration an install of a row updates. A family can hold several builds of one engine (one
// beside a block of the catalog's own, and the engine's own id), and a plan is looked up by engine:
// every install of a build row names that build's own registration, so the update lands where the
// person asked and the models of that build keep running on it. An engine that is not there names
// none and is installed under the plan's own id.

const TESTED = 'llama-cpp-b12977';

async function loaded(): Promise<{ product: ProductSnapshot; dashboard: Dashboard | null }> {
  const scenario = await loadScenario('ready');
  return { product: withPlatform(scenario.product, 'linux'), dashboard: scenario.dashboard };
}

function viewOf(product: ProductSnapshot, dashboard: Dashboard | null, offers = false): Overview {
  return overview({ product, dashboard, facts: engineFacts(product, 'linux', offers) });
}

function rows(view: Overview): readonly Row[] {
  return view.families.flatMap((family) => family.rows);
}

function buildOf(view: Overview, id: string): Build {
  const row = rows(view).find((candidate): candidate is Build => candidate.kind === 'build' && candidate.runtime.id === id);
  if (row === undefined) throw new Error(`no build ${id}`);
  return row;
}

function missingOf(view: Overview, backend: string): Missing {
  const row = rows(view).find((candidate): candidate is Missing => candidate.kind === 'missing' && candidate.backend === backend);
  if (row === undefined) throw new Error(`no missing ${backend}`);
  return row;
}

/** `product` with a second registration of the tested llama.cpp build beside the first. */
function beside(product: ProductSnapshot): ProductSnapshot {
  const first = product.runtimes.find((runtime) => runtime.id === TESTED);
  if (first === undefined) throw new Error(`no runtime ${TESTED}`);
  const second: RuntimeRegistration = { ...first, id: `${TESTED}-beside`, version: 'b11574' };
  return { ...product, runtimes: [...product.runtimes, second] };
}

describe('the request of a build row', () => {
  it('names that build as the runtime the install updates, whatever the install is', async () => {
    const { product, dashboard } = await loaded();
    const view = viewOf(product, dashboard);
    const row = buildOf(view, TESTED);
    for (const intent of ['update', 'repair', 'install', 'switch'] as const) {
      expect(requestOf(intent, row, 'llama.cpp').runtime, intent).toBe(TESTED);
    }
  });

  it('names each of two registrations of one engine its own, never the other', async () => {
    const { product, dashboard } = await loaded();
    const view = viewOf(beside(product), dashboard);
    expect(requestOf('update', buildOf(view, TESTED), 'llama.cpp').runtime).toBe(TESTED);
    expect(requestOf('update', buildOf(view, `${TESTED}-beside`), 'llama.cpp').runtime).toBe(`${TESTED}-beside`);
  });

  it('carries what the dialog shows: the engine, the row, the version it has now', async () => {
    const { product, dashboard } = await loaded();
    const row = buildOf(viewOf(product, dashboard), TESTED);
    const request = requestOf('repair', row, 'llama.cpp');
    expect(request).toEqual({ intent: 'repair', backend: 'llama-cpp', engine: 'llama.cpp', rowKey: TESTED, offer: null, current: row.runtime.version, runtime: TESTED });
  });

  it('carries the newer version of an update that is an offer, and none for a tested one', async () => {
    const { product, dashboard } = await loaded();
    const offered = buildOf(viewOf(product, dashboard, true), TESTED);
    expect(offered.update?.kind).toBe('offer');
    const request = requestOf('update', offered, 'llama.cpp');
    expect(request.offer).toBe(offered.update?.kind === 'offer' ? offered.update.newer : null);
    // A repair and a reinstall never install an untried version.
    expect(requestOf('repair', offered, 'llama.cpp').offer).toBeNull();
    const pinned = buildOf(viewOf(product, dashboard), TESTED);
    expect(pinned.update).toBeNull();
    expect(requestOf('update', pinned, 'llama.cpp').offer).toBeNull();
  });

  it('names the build to switch to, and only a switch does', async () => {
    const { product, dashboard } = await loaded();
    const row = buildOf(viewOf(product, dashboard), TESTED);
    const switchTo = { kind: 'cuda', variant: 'cuda-13.4', kept: false } as const;
    expect(requestOf('switch', row, 'llama.cpp', switchTo).switchTo).toEqual(switchTo);
    expect(requestOf('update', row, 'llama.cpp').switchTo).toBeUndefined();
  });
});

describe('the request of an engine that is not there', () => {
  it('names no runtime: the install goes under the plan\'s own id', async () => {
    const { product, dashboard } = await loaded();
    const row = missingOf(viewOf(product, dashboard), 'polystrata');
    const request = requestOf('install', row, 'PolyStrata');
    expect(request.runtime).toBeNull();
    expect(request).toEqual({ intent: 'install', backend: 'polystrata', engine: 'PolyStrata', rowKey: row.key, offer: null, current: null, runtime: null });
  });
});
