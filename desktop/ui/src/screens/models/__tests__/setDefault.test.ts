import { describe, expect, it } from 'vitest';

import type { Dashboard, ProductSnapshot } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { buildItems, type ModelItem } from '../items';
import { canSetDefault, setDefaultAction } from '../setDefault';
import { cardTagsOf, defaultTagOf, tagsOf } from '../words';

// "Set as default" on a row of the Models screen: which row is the default (the saved catalog first,
// the daemon's reading second, a name that is an alias resolved), what the menu offers, what it sends.

async function items(change: (dashboard: Dashboard, product: ProductSnapshot) => { dashboard: Dashboard; product: ProductSnapshot } = (dashboard, product) => ({ dashboard, product })): Promise<readonly ModelItem[]> {
  const loaded = await loadScenario('ready');
  if (loaded.dashboard === null) throw new Error('the ready scenario has a dashboard');
  const { dashboard, product } = change(loaded.dashboard, loaded.product);
  const live = liveStateOf({ connection: loaded.connection, dashboard, product });
  return buildItems({ dashboard, product, live });
}

const defaults = (rows: readonly ModelItem[]): string[] => rows.filter((row) => row.isDefault).map((row) => row.key);

describe('which row is the default', () => {
  it('the one the daemon serves, when the catalog snapshot states none', async () => {
    expect(defaults(await items())).toEqual(['strata-swift-1-5-iq3-s']);
  });

  it('the one the saved catalog names, even before the daemon has reloaded it', async () => {
    const rows = await items((dashboard, product) => ({
      dashboard,
      product: { ...product, catalog: { ...product.catalog, settings: { ...product.catalog.settings, default_model: 'halo-e4b' } } },
    }));

    expect(defaults(rows)).toEqual(['halo-e4b']);
  });

  it('the row an alias names', async () => {
    const rows = await items((dashboard, product) => ({
      dashboard: { ...dashboard, models: { ...dashboard.models, models: dashboard.models.models.map((row) => (row.key === 'gale-code-24b' ? { ...row, alias: 'coder' } : row)) } },
      product: { ...product, catalog: { ...product.catalog, settings: { ...product.catalog.settings, default_model: 'coder' } } },
    }));

    expect(defaults(rows)).toEqual(['gale-code-24b']);
  });

  it('no row, when the name is none of them', async () => {
    const rows = await items((dashboard, product) => ({ dashboard: { ...dashboard, models: { ...dashboard.models, default_model: 'absent' } }, product }));

    expect(defaults(rows)).toEqual([]);
  });
});

describe('the menu', () => {
  it('offers "Set as default" for every row but the default', async () => {
    const rows = await items();

    expect(rows.filter(canSetDefault).map((row) => row.key)).toEqual(rows.filter((row) => row.key !== 'strata-swift-1-5-iq3-s').map((row) => row.key));
    expect(rows.find((row) => row.key === 'strata-swift-1-5-iq3-s')).toSatisfy((row: ModelItem) => !canSetDefault(row));
  });

  it('sends set_default_model with the row\'s key', async () => {
    const halo = (await items()).find((row) => row.key === 'halo-e4b');
    if (halo === undefined) throw new Error('a row of the ready scenario');

    expect(setDefaultAction(halo)).toEqual({ action: 'set_default_model', key: 'halo-e4b' });
  });
});

describe('the tag', () => {
  it('is "Default" / "Standard" on the default row only, first among a card\'s tags', async () => {
    const rows = await items();
    const en = createI18n('en');
    const de = createI18n('de');
    const aster = rows.find((row) => row.key === 'strata-swift-1-5-iq3-s');
    const halo = rows.find((row) => row.key === 'halo-e4b');
    if (aster === undefined || halo === undefined) throw new Error('rows of the ready scenario');

    expect(defaultTagOf(aster, en)).toBe('Default');
    expect(defaultTagOf(aster, de)).toBe('Standard');
    expect(defaultTagOf(halo, en)).toBeUndefined();
    expect(cardTagsOf(aster, en)).toEqual(['Default', ...tagsOf(aster, en)]);
    expect(cardTagsOf(halo, en)).toEqual(tagsOf(halo, en));
  });

  it('and the menu entry and the toast have words in both languages', () => {
    const en = createI18n('en');
    const de = createI18n('de');

    expect([en.t('models.default.action'), de.t('models.default.action')]).toEqual(['Set as default', 'Als Standard setzen']);
    expect(en.t('models.default.done', { model: 'Halo' })).toBe('Halo is the default model now');
    expect(de.t('models.default.done', { model: 'Halo' })).toBe('Halo ist jetzt das Standardmodell');
  });
});
