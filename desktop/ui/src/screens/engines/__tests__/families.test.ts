import { describe, expect, it } from 'vitest';

import { engineFacts, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import type { ScenarioName } from '../../../api/fixtureOptions';
import { familyTiles } from '../families';
import { overview, type Build, type FamilyId, type Overview } from '../model';

async function tiles(name: ScenarioName) {
  const scenario = await loadScenario(name);
  const product = withPlatform(scenario.product, 'linux', false);
  const view = overview({ product, dashboard: scenario.dashboard, facts: engineFacts(product, 'linux', false) });
  return { view, tiles: familyTiles(view) };
}

const tileOf = (found: readonly ReturnType<typeof familyTiles>[number][], id: FamilyId) => {
  const tile = found.find((entry) => entry.id === id);
  if (tile === undefined) throw new Error(`no tile ${id}`);
  return tile;
};

const builds = (view: Overview, id: FamilyId): Build[] =>
  (view.families.find((family) => family.def.id === id)?.rows ?? []).flatMap((row) => (row.kind === 'build' ? [row] : []));

describe('the_strip_has_one_tile_per_engine', () => {
  it('tiles every family of the screen once, in the order of the table', async () => {
    const { view, tiles: found } = await tiles('ready');
    expect(found.map((tile) => tile.id)).toEqual(view.families.map((family) => family.def.id));
    expect(found).toHaveLength(6);
  });

  it('says missing for every engine on a PC with none, each tile selecting its own row', async () => {
    const { view, tiles: found } = await tiles('empty');
    expect(found.every((tile) => tile.state === 'missing' && !tile.partRepair)).toBe(true);
    for (const tile of found) {
      const family = view.families.find((entry) => entry.def.id === tile.id);
      expect(family?.rows.map((row) => row.key)).toContain(tile.rowKey);
    }
  });

  it('says active where a model runs, ready where a build works, repair where every build is broken, missing where there is none', async () => {
    const { view, tiles: found } = await tiles('ready');
    for (const tile of found) {
      const own = builds(view, tile.id);
      if (own.length === 0) expect(tile.state, tile.id).toBe('missing');
      else if (own.some((build) => build.status === 'running')) expect(tile.state, tile.id).toBe('active');
      else if (own.some((build) => build.status !== 'broken')) expect(tile.state, tile.id).toBe('ready');
      else expect(tile.state, tile.id).toBe('repair');
    }
    expect(found.some((tile) => tile.state === 'active')).toBe(true);
    expect(found.some((tile) => tile.state === 'missing')).toBe(true);
  });

  it('counts the models on the builds and those that wait, and selects the broken build first', async () => {
    const { view, tiles: found } = await tiles('ready');
    for (const tile of found) {
      const family = view.families.find((entry) => entry.def.id === tile.id);
      const expected = (family?.rows ?? []).reduce((sum, row) => sum + (row.kind === 'build' ? row.models : row.waiting), 0);
      expect(tile.models, tile.id).toBe(expected);
      const broken = builds(view, tile.id).find((build) => build.status === 'broken');
      if (broken !== undefined) expect(tile.rowKey, tile.id).toBe(broken.key);
    }
  });

  it('marks a working engine that has one broken build as partly in need of repair', async () => {
    const { view } = await tiles('ready');
    const family = view.families.find((entry) => entry.def.id === 'llama');
    if (family === undefined) throw new Error('the ready scenario has llama.cpp');
    const [first] = family.rows;
    if (first?.kind !== 'build') throw new Error('a build of llama.cpp');
    const working: Build = { ...first, status: 'idle', key: 'good' };
    const broken: Build = { ...first, status: 'broken', key: 'bad' };
    const patched: Overview = { ...view, families: view.families.map((entry) => (entry.def.id === 'llama' ? { ...entry, rows: [working, broken] } : entry)) };
    const tile = tileOf(familyTiles(patched), 'llama');
    expect(tile).toMatchObject({ state: 'ready', partRepair: true, rowKey: 'bad' });
    const allBroken = familyTiles({ ...patched, families: patched.families.map((entry) => (entry.def.id === 'llama' ? { ...entry, rows: [broken] } : entry)) });
    expect(tileOf(allBroken, 'llama')).toMatchObject({ state: 'repair', partRepair: false });
  });
});
