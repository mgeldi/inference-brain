import { describe, expect, it, vi } from 'vitest';

import { IbError } from '../../api';
import { createFixtureApi } from '../../api/fixtureApi';
import { loadScenario } from '../../api/fixtureData';
import { parseFixtureOptions } from '../../api/fixtureOptions';
import type { Dashboard, IbEvent, Notice, UiPrefs } from '../../api';
import { DEFAULT_PREFS, INITIAL_STATE, MAX_KEPT_TOASTS, createStore, reduce, toastOf, type AppState } from '../store';

async function dashboardOf(name: 'ready' | 'loading'): Promise<Dashboard> {
  const scenario = await loadScenario(name);
  if (scenario.dashboard === null) throw new Error('the scenario has no dashboard');
  return scenario.dashboard;
}

const PREFS: UiPrefs = { ...DEFAULT_PREFS, wizard_done: false };

describe('store_applies_events_and_keeps_only_the_latest_snapshot', () => {
  it('replaces the dashboard with each newer one and keeps no history of them', async () => {
    const ready = await dashboardOf('ready');
    const first = { ...ready, sampled_at_ms: 1_000 };
    const second = { ...ready, sampled_at_ms: 2_000 };
    const third = { ...ready, sampled_at_ms: 3_000 };

    let state: AppState = INITIAL_STATE;
    for (const dashboard of [first, second, third]) state = reduce(state, { kind: 'dashboard', dashboard });

    expect(state.dashboard).toBe(third);
    expect(Object.values(state).filter((value) => value === first || value === second)).toEqual([]);
  });

  it('drops a sample older than the one it holds', async () => {
    const ready = await dashboardOf('ready');
    const newer = { ...ready, sampled_at_ms: 5_000 };
    const older = { ...ready, sampled_at_ms: 4_000 };

    const state = reduce(reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: newer }), { kind: 'dashboard', dashboard: older });

    expect(state.dashboard).toBe(newer);
  });

  it('takes a dashboard as proof that the daemon answers only while it knows nothing else', async () => {
    const ready = await dashboardOf('ready');

    const heard = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: ready });
    const gone = reduce(reduce(INITIAL_STATE, { kind: 'connection', state: 'gone' }), { kind: 'dashboard', dashboard: ready });

    expect(INITIAL_STATE.connection).toBe('unknown');
    expect(heard.connection).toBe('connected');
    expect(gone.connection).toBe('gone');
  });

  it('keeps the connection, the window, the product, the quit and the preferences as the events say', async () => {
    const scenario = await loadScenario('ready');
    const events: IbEvent[] = [
      { kind: 'connection', state: 'lost' },
      { kind: 'window', state: { visible: false, focused: false } },
      { kind: 'product', snapshot: scenario.product },
      { kind: 'quit-progress', elapsedS: 12 },
    ];

    const state = events.reduce(reduce, reduce(INITIAL_STATE, { kind: 'prefs', prefs: PREFS }));

    expect(state.connection).toBe('lost');
    expect(state.window).toEqual({ visible: false, focused: false });
    expect(state.product).toBe(scenario.product);
    expect(state.quit).toEqual({ elapsedS: 12, savesState: false });
    expect(state.prefs).toBe(PREFS);
  });

  it('returns the same state object when nothing changed, so that nothing re-renders', async () => {
    const ready = await dashboardOf('ready');
    const older = { ...ready, sampled_at_ms: 1 };
    const held = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: { ...ready, sampled_at_ms: 2 } });

    expect(reduce(held, { kind: 'dashboard', dashboard: older })).toBe(held);
    expect(reduce(held, { kind: 'notice', notice: { kind: 'poll_failed', message: 'x' } })).toBe(held);
    expect(reduce(held, { kind: 'dismiss', id: 'nothing' })).toEqual(held);
  });
});

describe('notices and toasts', () => {
  const notices: readonly [Notice, string | null][] = [
    [{ kind: 'model_stopped_from_outside', model: 'm' }, 'notice.modelStoppedFromOutside'],
    [{ kind: 'model_reloaded', model: 'm' }, 'notice.modelReloaded'],
    [{ kind: 'resume_gave_up', model: 'm' }, 'notice.resumeGaveUp'],
    [{ kind: 'daemon_stopped_by_user' }, 'notice.daemonStoppedByUser'],
    [{ kind: 'prefs_restored', path: '/x' }, 'notice.prefsRestored'],
    [{ kind: 'token_regenerated' }, 'notice.tokenRegenerated'],
    [{ kind: 'daemon_gone' }, null],
    [{ kind: 'poll_failed', message: 'x' }, null],
    [{ kind: 'daemon_start_failed', message: 'x' }, null],
  ];

  it.each(notices)('turns %j into the toast %s (or none)', (notice, title) => {
    expect(toastOf(notice)?.title ?? null).toBe(title);
  });

  it('puts the newest toast first, gives each its own id, and keeps a bounded few', () => {
    let state: AppState = INITIAL_STATE;
    for (let index = 0; index < MAX_KEPT_TOASTS + 3; index += 1) {
      state = reduce(state, { kind: 'notice', notice: { kind: 'model_reloaded', model: `m${String(index)}` } });
    }

    expect(state.toasts).toHaveLength(MAX_KEPT_TOASTS);
    expect(state.toasts[0]?.values?.model).toBe(`m${String(MAX_KEPT_TOASTS + 2)}`);
    expect(new Set(state.toasts.map((toast) => toast.id)).size).toBe(MAX_KEPT_TOASTS);
  });

  it('dismisses one toast by its id', () => {
    const one = reduce(INITIAL_STATE, { kind: 'notice', notice: { kind: 'token_regenerated' } });
    const two = reduce(one, { kind: 'notice', notice: { kind: 'model_reloaded', model: 'm' } });
    const id = two.toasts.at(-1)?.id ?? '';

    expect(reduce(two, { kind: 'dismiss', id }).toasts.map((toast) => toast.title)).toEqual(['notice.modelReloaded']);
  });

  it('tells an unreadable payload once per source, and never says what was in it', () => {
    const event: IbEvent = { kind: 'invalid', source: 'ib://dashboard', detail: 'status.model' };

    const once = reduce(INITIAL_STATE, event);
    const twice = reduce(once, { ...event, detail: 'other.key' });

    expect(once.toasts).toHaveLength(1);
    expect(JSON.stringify(once.toasts)).not.toContain('status.model');
    expect(twice).toBe(once);
  });

  it('counts announcements up so that the same words are heard twice', () => {
    const say = (state: AppState) => reduce(state, { kind: 'announce', politeness: 'polite', text: 'Ready' });

    const state = say(say(INITIAL_STATE));

    expect(state.polite).toEqual({ seq: 2, text: 'Ready' });
    expect(state.assertive.seq).toBe(0);
  });
});

describe('the store over an API', () => {
  async function started(scenario: Parameters<typeof parseFixtureOptions>[0]) {
    const api = await createFixtureApi(parseFixtureOptions(scenario));
    const store = createStore(api);
    const stop = store.start();
    // The fixture says where things stand in a microtask; the reads answer in the next ones.
    await vi.waitFor(() => {
      expect(store.getState().prefs).not.toBeNull();
      expect(store.getState().product).not.toBeNull();
    });
    return { api, store, stop };
  }

  it('reads what is already there and then follows the shell', async () => {
    const { api, store, stop } = await started('?scenario=ready');

    expect(store.getState().connection).toBe('connected');
    expect(store.getState().dashboard?.status.model).toBe('strata-swift-1-5-iq3-s');
    expect(store.getState().prefs?.wizard_done).toBe(true);

    await api.fixture.setScenario('daemon-gone');
    expect(store.getState().connection).toBe('gone');
    stop();
  });

  it('says so to a subscriber when something changed, and not after it stopped listening', async () => {
    const { api, store, stop } = await started('?scenario=ready');
    const heard = vi.fn();
    const unsubscribe = store.subscribe(heard);

    api.fixture.push({ kind: 'connection', state: 'lost' });
    expect(heard).toHaveBeenCalledTimes(1);

    unsubscribe();
    api.fixture.push({ kind: 'connection', state: 'connected' });
    expect(heard).toHaveBeenCalledTimes(1);
    stop();
  });

  it('applies a preference at once and asks the shell to keep it', async () => {
    const { api, store, stop } = await started('?scenario=ready');

    await store.setPrefs({ theme: 'light', mode: 'expert' });

    expect(store.getState().prefs).toMatchObject({ theme: 'light', mode: 'expert' });
    expect(await api.prefs.get()).toMatchObject({ theme: 'light', mode: 'expert' });
    expect(api.fixture.calls).toContain('prefs.set');
    stop();
  });

  it('keeps the preference in use and tells the person when the shell cannot keep it', async () => {
    const { api, store, stop } = await started('?scenario=ready');
    vi.spyOn(api.prefs, 'set').mockRejectedValue(new IbError('refused', 'no'));

    await store.setPrefs({ contrast: 'high' });

    expect(store.getState().prefs?.contrast).toBe('high');
    expect(store.getState().toasts[0]?.title).toBe('notice.prefsNotSaved');
    stop();
  });

  it('reads the session’s language beside the preferences and has it before them (review L7)', async () => {
    const api = await createFixtureApi(parseFixtureOptions('?scenario=ready'));
    Object.assign(api.prefs, { session: () => Promise.resolve('de' as const) });
    const store = createStore(api);
    const seen: AppState['sessionLanguage'][] = [];
    store.subscribe(() => {
      const state = store.getState();
      if (state.prefs === null) return;
      if (seen.length === 0) seen.push(state.sessionLanguage);
    });
    const stop = store.start();
    await vi.waitFor(() => {
      expect(store.getState().prefs).not.toBeNull();
    });
    // The first state with the preferences already carries the language: the window paints once.
    expect(seen).toEqual(['de']);
    stop();
  });

  it('leaves the language to the webview when the shell cannot say it', async () => {
    const api = await createFixtureApi(parseFixtureOptions('?scenario=ready'));
    Object.assign(api.prefs, { session: () => Promise.reject(new IbError('failed', 'no')) });
    const store = createStore(api);
    const stop = store.start();
    await vi.waitFor(() => {
      expect(store.getState().prefs).not.toBeNull();
    });
    expect(store.getState().sessionLanguage).toBeNull();
    expect(store.getState().toasts).toEqual([]);
    stop();
  });

  it('uses the defaults, and says so, when the preferences cannot be read', async () => {
    const api = await createFixtureApi(parseFixtureOptions('?scenario=ready'));
    vi.spyOn(api.prefs, 'get').mockRejectedValue(new IbError('failed', 'no'));
    const store = createStore(api);
    const stop = store.start();

    await vi.waitFor(() => {
      expect(store.getState().prefs).toEqual(DEFAULT_PREFS);
    });
    expect(store.getState().toasts[0]?.title).toBe('notice.prefsRestored');
    stop();
  });
});

describe('the daemon the owner stopped', () => {
  it('is remembered from the notice until the daemon answers again', () => {
    const stopped = reduce(INITIAL_STATE, { kind: 'notice', notice: { kind: 'daemon_stopped_by_user' } });
    expect(stopped.daemonStopped).toBe(true);
    expect(reduce(stopped, { kind: 'connection', state: 'gone' }).daemonStopped).toBe(true);
    expect(reduce(stopped, { kind: 'connection', state: 'connected' }).daemonStopped).toBe(false);
    expect(reduce(INITIAL_STATE, { kind: 'notice', notice: { kind: 'daemon_gone' } }).daemonStopped).toBe(false);
  });
});

describe('a newer version of the app', () => {
  it('has what is known of it read again when the shell tells of one, and says so once', () => {
    const known = { current: '0.10.0', newer: null, way: 'setup', ready: false, automatic: true, checked_ms: null } as const;
    const before = reduce(INITIAL_STATE, { kind: 'app-update', facts: known });
    const told = reduce(before, { kind: 'notice', notice: { kind: 'app_update_available', version: '0.11.0' } });
    expect(told.appUpdate).toBeNull();
    expect(told.toasts.map((toast) => [toast.title, toast.values])).toEqual([['appUpdate.title', { version: '0.11.0' }]]);
  });
});
