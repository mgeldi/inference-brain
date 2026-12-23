import { describe, expect, it } from 'vitest';

import { EngineFactsSchema } from '../../../api/engines';
import { engineFacts } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { parseFixtureOptions } from '../../../api/fixtureOptions';
import type { ProductSnapshot, RuntimeRegistration } from '../../../api/types';
import wire from '../../../api/wire/engines.json';
import { overview, type Build, type Overview, type Row } from '../model';
import { primaryOf } from '../rowActions';

// The Engines screen over the document the shell writes (`api/wire/engines.json`, written by the
// Rust types) instead of the fixture's. The runtimes are the ones that document is about.

function registration(id: string, version: string, ownership: 'managed' | 'adopted', backend = 'llama-cpp'): RuntimeRegistration {
  return {
    id,
    backend,
    label: id,
    version,
    program: `/opt/engines/${id}/server`,
    runtime_dir: null,
    ownership,
    source: null,
    integrity: null,
    previous: [],
  };
}

async function snapshot(): Promise<ProductSnapshot> {
  const { product } = await loadScenario('ready');
  return {
    ...product,
    runtimes: [
      registration('llama-cpp', 'b13677', 'managed'),
      registration('llama-cpp-old', 'b11000', 'managed'),
      registration('llama-cpp-own', 'own', 'adopted'),
      registration('llama-cpp-adopted', 'b13677', 'adopted'),
      registration('llama-cpp-lost', 'b13677', 'managed'),
      registration('ninfer-0.7.0', '0.7.0', 'adopted', 'ninfer'),
    ],
    catalog: { ...product.catalog, models: [] },
  };
}

function builds(view: Overview): Build[] {
  return view.families.flatMap((family) => family.rows).filter((row: Row): row is Build => row.kind === 'build');
}

async function viewOf(name: keyof typeof wire): Promise<Overview> {
  return overview({ product: await snapshot(), dashboard: null, facts: EngineFactsSchema.parse(wire[name]) });
}

function build(view: Overview, id: string): Build {
  const found = builds(view).find((candidate) => candidate.key === id);
  if (found === undefined) throw new Error(`no build ${id}`);
  return found;
}

describe('the screen over what the shell writes', () => {
  it('says how far each build is known, in the words of the library', async () => {
    const view = await viewOf('linux_offers_on');
    expect(build(view, 'llama-cpp').verification).toBe('tested');
    expect(build(view, 'llama-cpp-old').verification).toBe('untested');
    expect(build(view, 'llama-cpp-own').verification).toBe('untested');
    expect(build(view, 'llama-cpp-adopted').verification).toBe('unverified');
    // NInfer has a tested pin on Linux now (`06013e6`, built from source): the owner's own 0.7.0 is another version of it.
    expect(build(view, 'ninfer-0.7.0').verification).toBe('untested');
    expect(primaryOf(build(view, 'llama-cpp-own'), 'linux', false)).toEqual({ kind: 'test', reason: 'engines.reason.test' });
  });

  it('marks a build whose program is gone as needing repair, from the library and not from a model', async () => {
    const view = await viewOf('linux_offers_off');
    const lost = build(view, 'llama-cpp-lost');
    expect(lost.status).toBe('broken');
    expect(lost.health).toMatchObject({ state: 'broken', code: 'program_missing', subject: '/nonexistent/inference-brain/llama-server' });
    expect(view.needRepair).toBe(2);
    expect(primaryOf(lost, 'linux', false)?.kind).toBe('repair');
  });

  it('offers the pinned version first, an offer only on the pinned one, and nothing over an adopted build', async () => {
    const on = await viewOf('linux_offers_on');
    expect(on.offersEnabled).toBe(true);
    expect(on.offersAvailable).toBe(true);
    expect(build(on, 'llama-cpp').update).toMatchObject({ kind: 'offer', version: 'b11600' });
    expect(build(on, 'llama-cpp-old').update).toEqual({ kind: 'pinned', version: 'b13677' });
    expect(build(on, 'llama-cpp-own').update).toBeNull();
    expect(build(on, 'llama-cpp-adopted').update).toBeNull();

    const off = await viewOf('linux_offers_off');
    expect(off.offersEnabled).toBe(false);
    expect(build(off, 'llama-cpp').update).toBeNull();
    expect(build(off, 'llama-cpp-old').update).toEqual({ kind: 'pinned', version: 'b13677' });
  });

  it('offers no older tested version over a newer one the person installed', async () => {
    const product = await snapshot();
    const newer = { ...product, runtimes: [registration('llama-cpp', 'b13900', 'managed')] };
    const view = overview({ product: newer, dashboard: null, facts: EngineFactsSchema.parse(wire.linux_offers_off) });
    expect(build(view, 'llama-cpp').update).toBeNull();
  });

  it('knows the switch has nothing behind it when the product has no source of newer versions', async () => {
    const none = await viewOf('linux_no_feed');
    expect(none.offersAvailable).toBe(false);
    expect(builds(none).every((candidate) => candidate.update?.kind !== 'offer')).toBe(true);
  });

  it('shows the guided steps that were seen: WSL and the card, not what happens inside the distribution', async () => {
    const view = await viewOf('windows_ready');
    const vllm = view.families.flatMap((family) => family.rows).find((row) => row.kind === 'missing' && row.backend === 'vllm');
    if (vllm?.kind !== 'missing') throw new Error('no vLLM row');
    expect(vllm.guided?.steps.map((step) => step.done)).toEqual([true, true, false, false]);
    // The WSL2 route installs the Linux build and names its version; the native install has its own pin.
    expect(vllm.guided?.command).toBe('pip install vllm==0.35.0');
    expect(vllm.guided?.version).toBe('0.35.0');
    expect(vllm.runsOn).toEqual(['CUDA 13.2']);
    expect(vllm.pinned).toBe('0.34.0');
  });
});

describe('the fixture keeps the same promise', () => {
  it('has a feed unless the page asks for none, and then lists no offer however the switch stands', async () => {
    const { product } = await loadScenario('ready');
    const withFeed = engineFacts(product, 'linux', true);
    expect(withFeed.offers_available).toBe(true);
    expect(withFeed.builds.some((fact) => fact.newer !== null)).toBe(true);
    const without = engineFacts(product, 'linux', true, false);
    expect(without).toMatchObject({ offers_enabled: true, offers_available: false });
    expect(without.builds.every((fact) => fact.newer === null)).toBe(true);
    expect(parseFixtureOptions('?facts=nofeed').facts).toBe('nofeed');
  });
});
