import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { I18nProvider } from '../../../i18n/react';
import { actionOf, engineCards, firstChoice, installable } from '../../wizard/engines';
import { factsOf } from '../../wizard/steps';
import { familyTiles } from '../families';
import { MissingCard } from '../MissingCard';
import { adoptableBackends, overview } from '../model';
import { primaryOf } from '../rowActions';
import { StatusCell } from '../StatusCell';

const noop = () => undefined;

async function viewFor(compatibility: 'incompatible_gpu' | 'unknown' | 'compatible' | 'driver_too_old', installed = false) {
  const { product: empty } = await loadScenario('empty');
  const { product: ready } = await loadScenario('ready');
  const runtime = ready.runtimes[0];
  if (!runtime) throw new Error('the ready scenario needs an installed engine');
  const product = {
    ...empty,
    support: empty.support.map((entry) => entry.backend === 'basalt'
      ? { ...entry, hardware_compatibility: compatibility, install_available: compatibility !== 'incompatible_gpu' }
      : entry),
    runtimes: installed ? [{ ...runtime, backend: 'basalt', id: 'basalt' }] : [],
  };
  const view = overview({ product, dashboard: null, facts: null });
  const row = view.families.find((family) => family.def.id === 'basalt')?.rows[0];
  if (!row) throw new Error('Basalt must stay visible');
  return { view, row, product };
}

describe('Basalt on an incompatible GPU', () => {
  it('shows the reason in German and offers neither install nor adoption', async () => {
    const { view, row, product } = await viewFor('incompatible_gpu');
    expect(row.kind).toBe('missing');
    if (row.kind !== 'missing') throw new Error('the PC has no registered engines');
    expect(primaryOf(row, 'windows', false)).toBeNull();
    expect(adoptableBackends(product).map((entry) => entry.backend)).not.toContain('basalt');
    expect(familyTiles(view).find((tile) => tile.id === 'basalt')?.state).toBe('incompatible');
    expect(view.missing).not.toContain('basalt');
    const html = renderToStaticMarkup(
      <I18nProvider language="de"><TooltipProvider>
        <StatusCell row={row} system="windows" job={null} />
        <MissingCard row={row} engine="Basalt" job={null} onAdopt={noop} onInstall={noop} onCancel={noop} />
      </TooltipProvider></I18nProvider>,
    );
    expect(html).toContain('Inkompatibel');
    expect(html).toContain('Blackwell');
    expect(html).not.toContain('<button');
  });

  it('keeps an installed entry visible without counting it as ready or offering another build', async () => {
    const { view, row, product } = await viewFor('incompatible_gpu', true);
    expect(row.kind).toBe('build');
    expect(view.ready).toBe(0);
    expect(adoptableBackends(product).map((entry) => entry.backend)).not.toContain('basalt');
    expect(primaryOf(row, 'windows', false)).toBeNull();
    expect(primaryOf(row, 'windows', true)?.kind).toBe('cancel');
    expect(familyTiles(view).find((tile) => tile.id === 'basalt')?.state).toBe('incompatible');
  });

  it('blocks the wizard even with Basalt registered and an automatic route in a cached ranking', async () => {
    const { product } = await viewFor('incompatible_gpu', true);
    const base = product.engine_ranking.engines[0];
    if (!base) throw new Error('the scenario needs a ranked engine');
    const stale = { ...base, backend: 'basalt', recommended: true, route: { kind: 'automatic' as const } };
    const pc = { ...product, catalog_state: { state: 'present' as const }, engine_ranking: { ...product.engine_ranking, engines: [stale] } };
    const cards = engineCards(pc);
    expect(cards[0]?.selectable).toBe(false);
    expect(firstChoice(cards, 'basalt')).toBeNull();
    expect(installable(cards)).toEqual([]);
    if (!cards[0]) throw new Error('the blocked engine is visible');
    expect(actionOf(cards[0])).toBe('blocked');
    expect(factsOf({ product: pc, dashboard: null, connection: 'connected' }).engine).toBe(false);
  });

  it.each(['unknown', 'compatible', 'driver_too_old'] as const)('keeps the recipe available for a %s verdict', async (verdict) => {
    const { row, product, view } = await viewFor(verdict);
    expect(primaryOf(row, 'windows', false)?.kind).toBe('install');
    expect(adoptableBackends(product).map((entry) => entry.backend)).toContain('basalt');
    expect(familyTiles(view).find((tile) => tile.id === 'basalt')?.state).toBe('missing');
  });
});
