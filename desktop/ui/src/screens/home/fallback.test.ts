import { describe, expect, it } from 'vitest';

import type { Dashboard } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import { SCENARIO_NAMES, type ScenarioName } from '../../api/fixtureOptions';
import { liveStateOf } from '../../app/liveState';
import { createI18n } from '../../i18n';
import { fallbackOf } from './fallback';
import { headOf } from './headModel';

// The switch to the fallback model in the more-actions menu of the start page: in which states the head
// offers it, which model it names, and when it cannot be pressed because that model already runs.

async function state(name: ScenarioName, change: (dashboard: Dashboard) => Dashboard = (dashboard) => dashboard) {
  const scenario = await loadScenario(name);
  const dashboard = scenario.dashboard === null ? null : change(scenario.dashboard);
  const live = liveStateOf({ connection: scenario.connection, dashboard, product: scenario.product });
  return { live, dashboard, product: scenario.product };
}

const withFallback = (key: string) => (dashboard: Dashboard): Dashboard => ({ ...dashboard, status: { ...dashboard.status, fallback_model: key } });

describe('the fallback model of the head', () => {
  it('is named by its shown name, and is not the model that runs', async () => {
    const { live, dashboard } = await state('ready');

    expect(fallbackOf(live, dashboard)).toEqual({ key: 'gale-code-24b', name: 'Gale Code 24B', active: false });
  });

  it('is the running model when the catalog names it as the fallback: the switch would change nothing', async () => {
    const { live, dashboard } = await state('ready', withFallback('strata-swift-1-5-iq3-s'));

    expect(fallbackOf(live, dashboard)).toEqual({ key: 'strata-swift-1-5-iq3-s', name: 'Swift 1.5 IQ3_S', active: true });
  });

  it('is named by its key when the model list does not hold it', async () => {
    const { live, dashboard } = await state('ready', withFallback('gone-from-the-list'));

    expect(fallbackOf(live, dashboard)?.name).toBe('gone-from-the-list');
  });

  it.each(['', '   '])('is not offered when the catalog names none (%j)', async (key) => {
    const { live, dashboard } = await state('ready', withFallback(key));

    expect(fallbackOf(live, dashboard)).toBeNull();
  });

  it('is not offered while no daemon answers', async () => {
    const { live, dashboard } = await state('daemon-gone');

    expect(dashboard).toBeNull();
    expect(fallbackOf(live, dashboard)).toBeNull();
  });

  it.each([
    ['ready', true],
    ['notel', true],
    ['sleeping', true],
    ['stopped-by-user', true],
    ['failed', true],
    ['loading', false],
    ['restoring', false],
    ['lease', false],
    ['empty', false],
  ] as const)('in the %s scenario the head offers it: %s', async (name, offered) => {
    const { live, dashboard } = await state(name);

    expect(fallbackOf(live, dashboard) !== null, `${name} (${live.kind})`).toBe(offered);
  });

  it('is never "already running" in a state where the model does not run', async () => {
    for (const name of ['sleeping', 'stopped-by-user', 'failed'] as const) {
      const { live, dashboard } = await state(name);
      const key = dashboard?.status.fallback_model ?? '';
      const again = fallbackOf(live, dashboard === null ? null : withFallback(live.model?.key ?? key)(dashboard));

      expect(again?.active, name).toBe(false);
    }
  });
});

describe('the more-actions menu with the fallback entry', () => {
  it('holds it between Restart and the logs, in both languages', async () => {
    for (const language of ['en', 'de'] as const) {
      const { live, dashboard, product } = await state('ready');
      const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs: dashboard?.sampled_at_ms ?? 0 }, createI18n(language));

      expect(head.more).toEqual(['stop', 'restart', 'fallback', 'logs']);
      expect(head.fallback?.name).toBe('Gale Code 24B');
    }
  });

  it('gives a failed model a menu, with the fallback in it', async () => {
    const { live, dashboard, product } = await state('failed');
    const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs: 0 }, createI18n('en'));

    expect(head.more).toEqual(['fallback']);
  });

  it('is left out when no fallback is configured, and the menu is what it was', async () => {
    const { live, dashboard, product } = await state('ready', withFallback(''));
    const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs: 0 }, createI18n('en'));

    expect(head.more).toEqual(['stop', 'restart', 'logs']);
    expect(head.fallback).toBeNull();
  });

  it('lists the entry exactly when the head carries an offer, and keeps the logs last', async () => {
    for (const name of SCENARIO_NAMES) {
      const { live, dashboard, product } = await state(name);
      const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs: 0 }, createI18n('en'));

      expect(head.more.includes('fallback'), name).toBe(head.fallback !== null);
      expect(head.more.at(-1) === 'logs' || !head.more.includes('logs'), name).toBe(true);
    }
  });
});
