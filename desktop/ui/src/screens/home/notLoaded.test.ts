import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import type { Dashboard } from '../../api';
import { describeLive, liveStateOf } from '../../app/liveState';
import { createI18n } from '../../i18n';
import { headLine, headOf, startTarget } from './headModel';

// A catalog that holds a model while none is loaded (a relaunch after a first load that failed, a
// daemon that has not been asked for a model yet): the start page names the model a start would
// load and says it is not loaded. It never says "No model yet" while Models lists one.

/** The stopped scenario with `change` applied to its status: a daemon that is up and holds nothing. */
async function idle(change: (status: Dashboard['status']) => Dashboard['status'], defaultModel?: string) {
  const scenario = await loadScenario('stopped-by-user');
  if (scenario.dashboard === null) throw new Error('no dashboard');
  const dashboard: Dashboard = {
    ...scenario.dashboard,
    status: change(scenario.dashboard.status),
    models: { ...scenario.dashboard.models, default_model: defaultModel ?? scenario.dashboard.models.default_model },
  };
  const live = liveStateOf({ connection: scenario.connection, dashboard, product: scenario.product });
  return { dashboard, live, product: scenario.product };
}

/**
 * A fresh daemon: nothing loaded, nothing remembered, nothing asked for, and no stop of the
 * owner's behind it.
 */
const fresh = (status: Dashboard['status']): Dashboard['status'] => ({
  ...status,
  last_event: 'initialized',
  recovery: null,
  transition: { generation: 0, phase: 'idle', requested_model: null, active_model: null, error: null, state: 'idle', action: null },
});

describe('the start page of a catalog with a model that is not loaded', () => {
  it('names the default model and says it is not loaded, with Start', async () => {
    const { dashboard, live, product } = await idle(fresh);
    const english = createI18n('en');

    const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs: dashboard.sampled_at_ms ?? 0 }, english);

    expect(head.title).toBe('Aster 35B-A3B');
    expect(head.label).toBe('Not loaded');
    expect(headLine(head)).toBe('Not loaded');
    expect(head.actions).toEqual(['start', 'switch']);
    expect(head.primary).toBe('start');
    expect(startTarget(live, dashboard)).toBe('aster-35b-a3b');
    expect(head.title).not.toBe('No model yet');
  });

  it('says the same in German', async () => {
    const { dashboard, live, product } = await idle(fresh);

    const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs: 0 }, createI18n('de'));

    expect(head.title).toBe('Aster 35B-A3B');
    expect(head.label).toBe('Nicht geladen');
    expect(head.title).not.toBe('Noch kein Modell');
  });

  it('keeps the sidebar card on the same model', async () => {
    const { live } = await idle(fresh);

    const words = describeLive(live, createI18n('en'));

    expect(words).toMatchObject({ name: 'Aster 35B-A3B', state: 'Not loaded' });
  });

  it('is the first model when the catalog names no default that it holds', async () => {
    const { live, dashboard } = await idle(fresh, '__setup_required__');

    expect(live.model?.key).toBe(dashboard.models.models[0]?.key);
    expect(live.label).toBe('state.notLoaded');
  });

  it('is still "stopped" for a model the owner stopped on purpose', async () => {
    const { dashboard, live, product } = await idle((status) => ({ ...fresh(status), last_event: 'model_stopped' }));
    const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs: 0 }, createI18n('en'));

    expect(head.title).toBe('Aster 35B-A3B');
    expect(head.label).toBe('Stopped');
  });

  it('is not a model when the setup is not done: the empty catalog still says so', async () => {
    const scenario = await loadScenario('empty');
    const live = liveStateOf({ connection: scenario.connection, dashboard: scenario.dashboard, product: scenario.product });
    const head = headOf({ live, dashboard: scenario.dashboard, product: scenario.product, daemonStopped: false, nowMs: 0 }, createI18n('en'));

    expect(head.title).toBe('No model yet');
    expect(head.label).toBe('Not set up yet');
  });

  it('does not offer a remembered model the catalog no longer has (WIN-273)', async () => {
    const { dashboard, live } = await idle((status) => ({
      ...fresh(status),
      last_event: 'model_stopped',
      hibernation: { ...status.hibernation, remembered_model: 'removed-row' },
    }));

    expect(live.model?.key).toBe('aster-35b-a3b');
    expect(startTarget(live, dashboard)).toBe('aster-35b-a3b');
  });

  it('does not name a model while one runs or loads: the model the state is about stays', async () => {
    const scenario = await loadScenario('ready');
    const live = liveStateOf({ connection: scenario.connection, dashboard: scenario.dashboard, product: scenario.product });

    expect(live.kind).toBe('ready');
    expect(live.label).toBe('state.ready');
  });
});
