import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import type { Dashboard } from '../../api';
import { liveOf, partsOf, selectionOf, type LiveHeld } from '../parts';
import { INITIAL_STATE, reduce, type AppState } from '../store';

// `useDashboard(...parts)` and `useLive()` hand a component the same object while what it reads has
// not changed, so that it renders for ten ticks of a moving GPU as often as the GPU is what it reads.
// The hooks are one line each over `partsOf` and `liveOf`; the browser spec
// (`e2e/tick-renders.spec.ts`) counts the renders of the real page.

const copy = <T>(value: T): T => structuredClone(value);

async function dashboardOf(): Promise<Dashboard> {
  const scenario = await loadScenario('ready');
  if (scenario.dashboard === null) throw new Error('the scenario has no dashboard');
  return scenario.dashboard;
}

/** What the shell sends on the next tick, parsed into a new tree: the clock moved, and `change` says what else. */
const nextTick = (state: AppState, change: (next: Dashboard) => void = () => undefined): AppState => {
  const next = copy(state.dashboard);
  if (next === null) throw new Error('no dashboard held');
  next.sampled_at_ms = (next.sampled_at_ms ?? 0) + 1000;
  change(next);
  return reduce(state, { kind: 'dashboard', dashboard: next });
};

describe('a component on useDashboard(...parts) is handed the same object until a part it names changes', () => {
  it('is null before the first dashboard', () => {
    expect(partsOf(null, null, ['models'])).toBeNull();
  });

  it('is the same object for ten ticks that change only the GPU, and the GPU as it is for a component that names it', async () => {
    let state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    let models = partsOf(null, state.dashboard, ['models', 'status']);
    let board = partsOf(null, state.dashboard, ['gpu']);
    const first = { models, board };
    let modelRenders = 1;
    let boardRenders = 1;

    for (let tick = 1; tick <= 10; tick += 1) {
      state = nextTick(state, (next) => {
        if (next.gpu !== null) next.gpu.memory_used_mib = (next.gpu.memory_used_mib ?? 0) + tick;
      });
      const nextModels = partsOf(models, state.dashboard, ['models', 'status']);
      const nextBoard = partsOf(board, state.dashboard, ['gpu']);
      if (nextModels !== models) modelRenders += 1;
      if (nextBoard !== board) boardRenders += 1;
      models = nextModels;
      board = nextBoard;
    }

    expect(modelRenders).toBe(1);
    expect(models).toBe(first.models);
    expect(boardRenders).toBe(11);
    expect(board).not.toBe(first.board);
  });

  it('is a new object when a row of the list changes, and not for the part it did not name', async () => {
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    const models = partsOf(null, state.dashboard, ['models']);
    const status = partsOf(null, state.dashboard, ['status']);

    const after = nextTick(state, (next) => {
      const row = next.models.models[0];
      if (row !== undefined) row.display_name = 'Renamed';
    });

    expect(partsOf(models, after.dashboard, ['models'])).not.toBe(models);
    expect(partsOf(models, after.dashboard, ['models'])?.models.models[0]?.display_name).toBe('Renamed');
    expect(partsOf(status, after.dashboard, ['status'])).toBe(status);
  });

  it('holds exactly the parts it names', async () => {
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });

    expect(Object.keys(partsOf(null, state.dashboard, ['models', 'status']) ?? {}).sort()).toEqual(['models', 'status']);
  });
});

describe('a component on useLive() is handed the same state while it says the same', () => {
  const options = {};

  it('is the same object for ten ticks that move the GPU and the clock', async () => {
    let state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    let held: LiveHeld = liveOf(null, state, options);
    const first = held.live;

    for (let tick = 1; tick <= 10; tick += 1) {
      state = nextTick(state, (next) => {
        if (next.gpu !== null) next.gpu.memory_used_mib = (next.gpu.memory_used_mib ?? 0) + tick;
      });
      held = liveOf(held, state, options);
    }

    expect(held.live).toBe(first);
  });

  it('is the same object when the dashboard is new but the state it tells is the same', async () => {
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    const held = liveOf(null, state, options);

    const after = nextTick(state, (next) => {
      next.status.pid_start_time = (next.status.pid_start_time ?? 0) + 60;
    });

    expect(after.dashboard).not.toBe(state.dashboard);
    expect(liveOf(held, after, options).live).toBe(held.live);
  });

  it('is a new object when the state changes, and says the new state', async () => {
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    const held = liveOf(null, state, options);

    const after = reduce(state, { kind: 'connection', state: 'lost' });
    const lost = liveOf(held, after, options);

    expect(held.live.kind).toBe('ready');
    expect(lost.live).not.toBe(held.live);
    expect(lost.live.kind).toBe('reconnecting');
  });

  it('reads a late answer as the last known state when the screen asks to', async () => {
    const state = reduce(reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() }), { kind: 'connection', state: 'lost' });

    expect(liveOf(null, state, { lateIsKnown: true }).live.kind).toBe('ready');
    expect(liveOf(null, state, {}).live.kind).toBe('reconnecting');
  });

  it('reads the stop of the daemon from this window when the screen asks to, and not otherwise', () => {
    const gone = reduce(INITIAL_STATE, { kind: 'connection', state: 'gone' });
    const stopped = reduce(gone, { kind: 'notice', notice: { kind: 'daemon_stopped_by_user' } });

    expect(stopped.daemonStopped).toBe(true);
    expect(liveOf(null, stopped, { stoppedByUser: true }).live.label).toBe('state.stopped');
    expect(liveOf(null, stopped, {}).live.label).toBe('state.gone');
  });
});

describe('a value worked out of the state is the same object until what it reads changes', () => {
  it('is the held selection while the state and the selector are the ones it was worked out for', async () => {
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    const select = (of: AppState): number => of.dashboard?.models.models.length ?? 0;

    const first = selectionOf(null, state, select);

    expect(selectionOf(first, state, select)).toBe(first);
  });

  it('keeps the value, as the same object, when the state moved and the value says the same', async () => {
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    const select = (of: AppState): { readonly count: number } => ({ count: of.dashboard?.models.models.length ?? 0 });

    const first = selectionOf(null, state, select);
    const later = selectionOf(first, nextTick(state), select);

    expect(later.seen).not.toBe(first.seen);
    expect(later.value).toBe(first.value);
  });

  it('is worked out again for a selector that is another one, though the store did not change', async () => {
    // a selector that reads a prop: the same state, asked about another key
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: await dashboardOf() });
    const names = state.dashboard?.models.models.map((row) => row.display_name) ?? [];
    expect(new Set(names).size).toBeGreaterThan(1);
    const nameAt = (index: number) => (of: AppState): string | undefined => of.dashboard?.models.models[index]?.display_name;

    const first = selectionOf(null, state, nameAt(0));
    const other = selectionOf(first, state, nameAt(1));

    expect(first.value).toBe(names[0]);
    expect(other.value).toBe(names[1]);
  });
});
