import { describe, expect, it } from 'vitest';

import { loadScenario } from '../api/fixtureData';
import { SCENARIO_NAMES, type ScenarioName } from '../api/fixtureOptions';
import { createI18n } from '../i18n';
import { bannerOf, describeLive, liveStateOf, type LiveKind } from './liveState';

async function live(name: ScenarioName, connection?: 'connected' | 'lost' | 'gone') {
  const scenario = await loadScenario(name);
  return liveStateOf({ connection: connection ?? scenario.connection, dashboard: scenario.dashboard, product: scenario.product });
}

describe('the live state of every scenario', () => {
  const expected: Readonly<Record<ScenarioName, LiveKind>> = {
    ready: 'ready',
    loading: 'loading',
    restoring: 'restoring',
    sleeping: 'sleeping',
    lease: 'lent',
    borrower: 'lent',
    failed: 'failed',
    notel: 'ready',
    empty: 'none',
    'daemon-gone': 'gone',
    'stopped-by-user': 'stopped',
    'many-models': 'ready',
    // UI7: both placements of a running model, drawn for the memory card.
    strata: 'ready',
    // The Strata pack on a Windows board, which attributes no memory to the engine.
    windows: 'ready',
    resident: 'ready',
    // AR2: the model card archive: the machine of `ready`, with its archived cards beside it.
    archived: 'ready',
  };

  it.each(SCENARIO_NAMES)('%s is what the sidebar says it is', async (name) => {
    expect((await live(name)).kind).toBe(expected[name]);
  });

  it('gives every state its own words in both languages', async () => {
    const english = createI18n('en');
    const german = createI18n('de');
    const states = await Promise.all(SCENARIO_NAMES.map((name) => live(name)));
    const kinds = new Map(states.map((state) => [state.kind, state]));

    for (const state of kinds.values()) {
      expect(describeLive(state, english).state, state.kind).not.toBe('');
      expect(describeLive(state, german).state, state.kind).not.toBe('');
    }
    // A state is never told by its glyph alone: every kind of the scenarios has its own words.
    expect(new Set([...kinds.values()].map((state) => state.label)).size).toBe(kinds.size);
    expect(describeLive(await live('ready'), english)).toEqual({
      name: 'Swift 1.5 IQ3_S',
      state: 'Ready',
      detail: 'Ready · GPU · :8081',
    });
    expect(describeLive(await live('ready'), german).detail).toBe('Bereit · GPU · :8081');
  });

  it('names the model a state is about, even when none runs', async () => {
    expect((await live('sleeping')).model?.name).toBe('Aster 35B-A3B');
    expect((await live('lease')).model?.name).toBe('Aster 35B-A3B');
    expect((await live('failed')).model?.key).toBe('aster-35b-a3b');
    expect((await live('notel')).model?.name).toBe('Cinder 27B');
    expect((await live('empty')).model).toBeNull();
  });

  it('is about the model a switch asked for from its first moment, not the one it stops', async () => {
    const scenario = await loadScenario('windows');
    const dashboard = scenario.dashboard;
    if (dashboard === null) throw new Error('the windows scenario has a dashboard');
    const switching = {
      ...dashboard,
      status: {
        ...dashboard.status,
        transition: dashboard.status.transition === null ? null : { ...dashboard.status.transition, phase: 'stopping' as const, state: 'running' as const, requested_model: 'qwen3-5-2b-q4-k-m' },
      },
    };
    const state = liveStateOf({ connection: 'connected', dashboard: switching, product: scenario.product });
    expect(state.model?.key).toBe('qwen3-5-2b-q4-k-m');
    expect(state.kind).toBe('loading');
  });

  it('says who has the GPU, why a model failed and that a stop was on purpose', async () => {
    const english = createI18n('en');

    // The card is the borrower's and none of the daemon's models is loaded: the card names the lease,
    // and the model last asked for is secondary and not loaded (LB1, `borrower.test.ts`).
    // The lease began with a model loaded and restores it afterwards: the model keeps its name.
    expect(describeLive(await live('lease'), english).detail).toBe('GPU lent · render-job');
    // A borrower holds the card and nothing of the daemon's comes back: the lease names the card,
    // and the model last asked for is secondary and not loaded (LB1, `borrower.test.ts`).
    expect(describeLive(await live('borrower'), english)).toEqual({
      name: 'GPU lent to voice-agent',
      state: 'GPU lent',
      detail: 'Last requested: Aster 35B-A3B · not loaded',
    });
    expect(describeLive(await live('failed'), english).detail).toBe('Failed · stopped unexpectedly');
    expect(describeLive(await live('stopped-by-user'), english).detail).toBe('Stopped · on purpose');
    expect(describeLive(await live('sleeping'), english).detail).toBe('Sleeping · memory saved');
    expect(describeLive(await live('empty'), english).detail).toBe('Not set up yet');
  });

  it('calls a sleep that kept nothing one that reloads, never one whose memory was saved (WIN-245)', async () => {
    const scenario = await loadScenario('sleeping');
    if (scenario.dashboard === null) throw new Error('the sleeping scenario has a dashboard');
    const hibernation = { ...scenario.dashboard.status.hibernation, restore_mode: 'cold_reload', conversation_kept: false };
    const cold = liveStateOf({
      connection: scenario.connection,
      dashboard: { ...scenario.dashboard, status: { ...scenario.dashboard.status, hibernation } },
      product: scenario.product,
    });

    expect(describeLive(cold, createI18n('en')).detail).toBe('Sleeping · reloads on the next request');
    expect(describeLive(cold, createI18n('de')).detail).toBe('Schläft · lädt bei der nächsten Anfrage neu');
  });

  it('shows how far a load is', async () => {
    const loading = await live('loading');

    expect(loading.details).toEqual([{ key: 'live.percent', values: { percent: 50 } }]);
  });

  it('puts the daemon first: not answering, answering late, not heard from yet', async () => {
    const english = createI18n('en');
    const ready = await loadScenario('ready');

    expect((await live('ready', 'gone')).kind).toBe('gone');
    expect((await live('ready', 'lost')).kind).toBe('reconnecting');
    expect(liveStateOf({ connection: 'unknown', dashboard: null, product: null }).kind).toBe('connecting');
    expect(describeLive(await live('daemon-gone'), english)).toMatchObject({ name: 'Background service', state: 'Not answering' });
    // The last numbers stay while it is late.
    expect((await live('ready', 'lost')).model?.name).toBe(ready.dashboard === null ? '' : 'Swift 1.5 IQ3_S');
  });

  it('wants a banner for a daemon that is gone or late, and for nothing else', () => {
    expect(bannerOf('gone')).toBe('gone');
    expect(bannerOf('lost')).toBe('lost');
    expect(bannerOf('connected')).toBeNull();
    expect(bannerOf('unknown')).toBeNull();
  });
});
