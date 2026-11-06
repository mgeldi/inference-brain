import { describe, expect, it } from 'vitest';

import type { Dashboard } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import type { ScenarioName } from '../../../api/fixtureOptions';
import { borrowerHoldsGpu, liveStateOf } from '../../../app/liveState';
import { createI18n, type Language } from '../../../i18n';
import { endpointRows } from '../../activity/endpoints';
import { savedOf } from '../../home/homeData';
import { buildItems, type ModelItem } from '../items';
import { optionOf } from '../pick';
import { isLoaded, removeStateOf } from '../remove';
import { actionOf, stateWords } from '../words';

// LB2: while a borrower holds the card and none of the daemon's own models is loaded, the daemon's
// transition record still names the model last requested. Its row on the Models screen, in the model
// picker and in the requests card reads as what it is — a model that is not loaded — and never as
// "lent", "paused" or "running". A model that was loaded when the lease began keeps the lent wording.

async function sceneOf(name: ScenarioName, change: (dashboard: Dashboard) => Dashboard = (dashboard) => dashboard) {
  const scenario = await loadScenario(name);
  if (scenario.dashboard === null) throw new Error(`${name} has no dashboard`);
  const dashboard = change(scenario.dashboard);
  const live = liveStateOf({ connection: scenario.connection, dashboard, product: scenario.product });
  const items = buildItems({ dashboard, product: scenario.product, live });
  return { scenario, dashboard, live, items };
}

/** The dashboard with the daemon's own model loaded beside the lease: the model was on the card when the lease began. */
const withModelLoaded = (dashboard: Dashboard): Dashboard => ({
  ...dashboard,
  status: { ...dashboard.status, model: dashboard.status.transition?.requested_model ?? null },
});

/** The dashboard with no model asked for at all. */
const withoutRecord = (dashboard: Dashboard): Dashboard => ({
  ...dashboard,
  status: {
    ...dashboard.status,
    transition: { ...dashboard.status.transition, requested_model: null, active_model: null, action: null } as Dashboard['status']['transition'],
  },
});

function rowOf(items: readonly ModelItem[], key: string): ModelItem {
  const found = items.find((item) => item.key === key);
  if (found === undefined) throw new Error(`no row ${key}`);
  return found;
}

const LANGUAGES: readonly Language[] = ['en', 'de'];

describe.each(['borrower'] as const)('the Models list while a borrower holds the card (%s scenario)', (name) => {
  it('knows the model of the stale record, and does not call it the model of the state', async () => {
    const { live, items } = await sceneOf(name);

    expect(live.model?.key, 'the record still names it').toBe('aster-35b-a3b');
    expect(borrowerHoldsGpu(live)).toBe(true);
    expect(items.filter((item) => item.live !== null)).toEqual([]);
  });

  it('draws the last requested model on the row of any stopped model, never as lent', async () => {
    const { items } = await sceneOf(name);
    const aster = rowOf(items, 'aster-35b-a3b');
    const other = rowOf(items, 'borealis-27b');

    expect(aster.live).toBeNull();
    expect(aster.glyph).toBe(other.glyph);
    expect(aster.glyph).not.toBe('lent');
    for (const language of LANGUAGES) {
      const i18n = createI18n(language);
      const words = stateWords(aster, i18n);
      expect(words, language).toBe(i18n.dynamic(aster.fit.kind === 'not-here' ? 'models.fit.notHere' : 'state.stopped'));
      expect(words.toLowerCase(), language).not.toMatch(/lent|verliehen|paused|pausiert|running|läuft|ready|bereit/);
    }
  });

  it('offers it Load like any model that is not loaded, and not a state', async () => {
    const { live, items } = await sceneOf(name);

    expect(actionOf(rowOf(items, 'aster-35b-a3b'), live)).toEqual({ kind: 'load', label: 'load', blocked: false });
    expect(actionOf(rowOf(items, 'aster-35b-a3b'), live)).toEqual(actionOf(rowOf(items, 'borealis-27b'), live));
  });

  it('is no model the daemon holds: it can be removed, and the picker calls it neither loaded nor running', async () => {
    const { items } = await sceneOf(name);
    const aster = rowOf(items, 'aster-35b-a3b');

    expect(isLoaded(aster)).toBe(false);
    expect(removeStateOf(aster)).toEqual({ kind: 'ready' });
    for (const language of LANGUAGES) {
      const option = optionOf(aster, createI18n(language), 'start');
      expect(option.running, language).toBe(false);
      expect(option.mark?.text ?? '', language).not.toMatch(/lent|verliehen|loaded|geladen|paused|pausiert/i);
      expect(option.glyph, language).not.toBe('lent');
    }
  });

  it('shows no endpoint of the model last requested in the requests card', async () => {
    const { scenario, dashboard, live } = await sceneOf(name);

    expect(endpointRows(dashboard, live, scenario.product, 40).filter((row) => row.role === 'main')).toEqual([]);
  });

  it('names no saved memory of a model the daemon does not remember', async () => {
    const { dashboard, live } = await sceneOf(name);

    expect(savedOf(live, dashboard.status, 4096)).toBeNull();
  });

  it('is the same when the daemon was never asked for a model', async () => {
    const { live, items } = await sceneOf(name, withoutRecord);

    expect(live.model).toBeNull();
    expect(items.filter((item) => item.live !== null)).toEqual([]);
  });
});

describe('the Models list while the daemon\'s own model was loaded when the lease began', () => {
  it('keeps the lent wording on that row and on no other', async () => {
    const { live, items } = await sceneOf('lease', withModelLoaded);

    expect(borrowerHoldsGpu(live)).toBe(false);
    expect(items.filter((item) => item.live !== null).map((item) => item.key)).toEqual(['aster-35b-a3b']);
    const aster = rowOf(items, 'aster-35b-a3b');
    expect(aster.live).toMatchObject({ kind: 'lent', glyph: 'lent', label: 'state.lent' });
    expect(aster.glyph).toBe('lent');
    expect(stateWords(aster, createI18n('en'))).toBe('GPU lent');
    expect(stateWords(aster, createI18n('de'))).toBe('GPU verliehen');
    expect(stateWords(rowOf(items, 'borealis-27b'), createI18n('en'))).not.toBe('GPU lent');
  });

  it('shows the state on the row, holds the model back from removal and keeps its endpoint', async () => {
    const { scenario, dashboard, live, items } = await sceneOf('lease', withModelLoaded);
    const aster = rowOf(items, 'aster-35b-a3b');

    expect(actionOf(aster, live)).toEqual({ kind: 'state', glyph: 'lent', label: 'state.lent' });
    expect(isLoaded(aster)).toBe(true);
    expect(optionOf(aster, createI18n('en'), 'start').running).toBe(true);
    expect(endpointRows(dashboard, live, scenario.product, null).find((row) => row.role === 'main')).toMatchObject({ glyph: 'lent', model: 'Aster 35B-A3B' });
  });

  it('names the saved memory of the model that is on the card', async () => {
    const { dashboard, live } = await sceneOf('lease', withModelLoaded);

    expect(savedOf(live, dashboard.status, 4096)).toEqual({ model: 'Aster 35B-A3B', bytes: 4096 });
    expect(savedOf(live, dashboard.status, 0)).toBeNull();
  });
});

describe('the saved memory while a borrower holds the card', () => {
  it('is named only when the daemon itself remembers that model', async () => {
    const remembered = await sceneOf('borrower', (dashboard) => ({
      ...dashboard,
      status: { ...dashboard.status, hibernation: { ...dashboard.status.hibernation, remembered_model: 'borealis-27b' } },
    }));

    expect(remembered.live.model?.key).toBe('borealis-27b');
    expect(savedOf(remembered.live, remembered.dashboard.status, 2048)).toEqual({ model: remembered.live.model?.name, bytes: 2048 });
  });
});
