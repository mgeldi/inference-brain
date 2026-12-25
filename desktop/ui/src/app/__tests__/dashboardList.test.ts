import { describe, expect, it, vi } from 'vitest';

import { completed } from '../../api/dashboardList';
import { createFixtureApi } from '../../api/fixtureApi';
import { loadScenario } from '../../api/fixtureData';
import { parseFixtureOptions } from '../../api/fixtureOptions';
import { DashboardEventSchema, DashboardSchema } from '../../api/schemas';
import type { Dashboard, DashboardUpdate } from '../../api';
import ready from '../../api/scenarios/ready.json';
import { INITIAL_STATE, createStore, needsTheWholeDashboard, reduce, type AppState } from '../store';

// The shell leaves the model list out of a dashboard event while the page holds the list of the
// revision the event names (`desktop/src-tauri/src/sent.rs`). The page keeps the list it has; when it
// has none for the revision (it is new, it missed the event that carried the list, it could not read
// it) it asks the shell for the whole document by command, and applies nothing half.

async function dashboardOf(): Promise<Dashboard> {
  const scenario = await loadScenario('ready');
  if (scenario.dashboard === null) throw new Error('the scenario has no dashboard');
  return scenario.dashboard;
}

/** The event the shell sends for `dashboard` when the page holds its list: every member but `models`. */
function without(dashboard: Dashboard, change: Partial<Dashboard> = {}): DashboardUpdate {
  const update: Partial<Dashboard> = { ...dashboard, ...change };
  delete update.models;
  return update as DashboardUpdate;
}

const later = (dashboard: Dashboard, by = 1000): Dashboard => ({ ...dashboard, sampled_at_ms: (dashboard.sampled_at_ms ?? 0) + by });

describe('the wire: a dashboard event with and without its list', () => {
  const wire = structuredClone(ready.dashboard) as Record<string, unknown>;
  const leaner = structuredClone(wire);
  delete leaner.models;

  it('reads a whole document as the command reads it', () => {
    expect(DashboardEventSchema.parse(wire)).toEqual(DashboardSchema.parse(wire));
  });

  it('reads a document without `models` as every other member, and no list', () => {
    const event = DashboardEventSchema.parse(leaner);
    const whole = DashboardSchema.parse(wire);
    expect(event.models).toBeUndefined();
    expect('models' in event).toBe(false);
    expect({ ...event, models: whole.models }).toEqual(whole);
    expect(event.models_revision).toBe(whole.models_revision);
  });

  it('is a document the command refuses without its list: what the page reads by command is always whole', () => {
    expect(DashboardSchema.safeParse(leaner).success).toBe(false);
  });

  it('refuses a list that is not one (the key is absent or a list, never anything else)', () => {
    expect(DashboardEventSchema.safeParse({ ...leaner, models: 7 }).success).toBe(false);
  });
});

describe('completing an event with the list the page holds', () => {
  it('is the event itself when it carries its list', async () => {
    const dashboard = await dashboardOf();
    expect(completed(null, dashboard)).toBe(dashboard);
    expect(completed(dashboard, later(dashboard))).toEqual(later(dashboard));
  });

  it('puts the held list, as the same object, into an event of its revision', async () => {
    const held = await dashboardOf();
    const done = completed(held, without(later(held)));

    expect(done?.models).toBe(held.models);
    expect(done?.sampled_at_ms).toBe(later(held).sampled_at_ms);
  });

  it('holds no list for a page that has no dashboard, another revision, or no revision to compare', async () => {
    const held = await dashboardOf();
    expect(completed(null, without(held))).toBeNull();
    expect(completed(held, without(held, { models_revision: (held.models_revision ?? 0) + 1 }))).toBeNull();
    expect(completed(held, without(held, { models_revision: null }))).toBeNull();
    expect(completed({ ...held, models_revision: null }, without(held, { models_revision: null }))).toBeNull();
  });
});

describe('the store applies an event without its list to the list it holds', () => {
  it('keeps the list and takes the rest', async () => {
    const dashboard = await dashboardOf();
    const first = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard });
    const update = without(later(dashboard), { gpu: dashboard.gpu === null ? null : { ...dashboard.gpu, memory_used_mib: 1 } });

    const second = reduce(first, { kind: 'dashboard', dashboard: update });

    expect(second.dashboard?.models).toBe(first.dashboard?.models);
    expect(second.dashboard?.sampled_at_ms).toBe(later(dashboard).sampled_at_ms);
    expect(second.dashboard?.gpu?.memory_used_mib).toBe(1);
    expect(needsTheWholeDashboard(first, { kind: 'dashboard', dashboard: update })).toBe(false);
  });

  it('applies nothing of an event for a list it does not hold, and says it must ask', async () => {
    const dashboard = await dashboardOf();
    const first = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard });
    const other = { kind: 'dashboard', dashboard: without(later(dashboard), { models_revision: (dashboard.models_revision ?? 0) + 1 }) } as const;

    expect(reduce(first, other)).toBe(first);
    expect(needsTheWholeDashboard(first, other)).toBe(true);
    // a page with no dashboard at all
    const lean = { kind: 'dashboard', dashboard: without(dashboard) } as const;
    expect(reduce(INITIAL_STATE, lean)).toBe(INITIAL_STATE);
    expect(needsTheWholeDashboard(INITIAL_STATE, lean)).toBe(true);
  });

  it('does not ask for the list on behalf of an event it would drop for being old', async () => {
    const dashboard = await dashboardOf();
    const first = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: later(dashboard, 5000) });
    const old = { kind: 'dashboard', dashboard: without(dashboard, { models_revision: 99 }) } as const;

    expect(needsTheWholeDashboard(first, old)).toBe(false);
    expect(reduce(first, old)).toBe(first);
  });

  it('never asks for an event that carries its list, or for one that is not a dashboard', async () => {
    const dashboard = await dashboardOf();
    expect(needsTheWholeDashboard(INITIAL_STATE, { kind: 'dashboard', dashboard })).toBe(false);
    expect(needsTheWholeDashboard(INITIAL_STATE, { kind: 'connection', state: 'lost' })).toBe(false);
  });
});

describe('a verdict carried through a load', () => {
  /** The `ready` scenario's list as the daemon serves it while a model loads: no row judged, the next revision. */
  const loadingOf = (dashboard: Dashboard): Dashboard => ({
    ...later(dashboard),
    models_revision: (dashboard.models_revision ?? 0) + 1,
    status: { ...dashboard.status, transition: dashboard.status.transition === null ? null : { ...dashboard.status.transition, phase: 'loading' } },
    models: { ...dashboard.models, models: dashboard.models.models.map((row) => ({ ...row, fit: null })) },
  });
  /** The verdict the card of the scenario's judged row shows. */
  const verdictOf = (state: AppState): string | undefined => state.dashboard?.models.models.find((row) => row.key === 'aster-35b-a3b')?.fit?.verdict;

  it('stays on the cards while the load goes on, and ends with the load for an event that carries no list', async () => {
    const dashboard = await dashboardOf();
    const loading = loadingOf(dashboard);

    const first = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard });
    const during = reduce(first, { kind: 'dashboard', dashboard: loading });
    expect(verdictOf(first)).toBe('gpu');
    expect(verdictOf(during), 'the card keeps the verdict it had').toBe('gpu');

    const still = reduce(during, { kind: 'dashboard', dashboard: without(later(loading, 1000)) });
    expect(verdictOf(still), 'an event without a list in the load holds it as well').toBe('gpu');

    // the load ends and the board stays unread: the list is the same revision, so no list travels
    const ended = without(later(loading, 2000), { status: dashboard.status });
    expect(needsTheWholeDashboard(still, { kind: 'dashboard', dashboard: ended })).toBe(false);
    const after = reduce(still, { kind: 'dashboard', dashboard: ended });
    expect(after.dashboard?.models, 'the list is the one the daemon served').toEqual(loading.models);
    expect(after.dashboard?.models.models.every((row) => row.fit === null)).toBe(true);
  });
});

/** A store over the fixture whose `dashboard()` answers as `answer` says. */
async function storeAsking(answer: () => Promise<Dashboard>, initial: AppState = INITIAL_STATE) {
  const api = await createFixtureApi(parseFixtureOptions('?scenario=ready'));
  const asked = vi.spyOn(api, 'dashboard').mockImplementation(answer);
  return { store: createStore(api, initial), asked };
}

/** Lets the promises of the store settle. */
const settled = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
};

describe('the time of an event', () => {
  it('an event another overtook is left out, and a clock set back does not stop the figures', async () => {
    const held = await dashboardOf();
    const page = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: held });
    const at = (by: number) => reduce(page, { kind: 'dashboard', dashboard: without(later(held, by)) }).dashboard?.sampled_at_ms;
    expect(at(-1000)).toBe(held.sampled_at_ms);
    expect(at(-3_600_000)).toBe(later(held, -3_600_000).sampled_at_ms);
  });
});

describe('a page that lacks the list asks the shell for the whole document', () => {
  it('asks once for events that arrive while the answer is out, and holds the document it is given', async () => {
    const dashboard = await dashboardOf();
    let answer: (document: Dashboard) => void = () => undefined;
    const { store, asked } = await storeAsking(() => new Promise((resolve) => { answer = resolve; }));

    store.dispatch({ kind: 'dashboard', dashboard: without(dashboard) });
    store.dispatch({ kind: 'dashboard', dashboard: without(later(dashboard)) });
    store.dispatch({ kind: 'dashboard', dashboard: without(later(dashboard, 2000)) });

    expect(asked).toHaveBeenCalledTimes(1);
    expect(store.getState().dashboard, 'nothing of an event without a list is applied').toBeNull();

    answer(later(dashboard, 2000));
    await settled();
    expect(store.getState().dashboard?.models).toEqual(dashboard.models);
    expect(store.getState().dashboard?.sampled_at_ms).toBe(later(dashboard, 2000).sampled_at_ms);

    // the page holds the list now: the next event without one is applied, and nothing is asked
    store.dispatch({ kind: 'dashboard', dashboard: without(later(dashboard, 3000)) });
    expect(asked).toHaveBeenCalledTimes(1);
    expect(store.getState().dashboard?.sampled_at_ms).toBe(later(dashboard, 3000).sampled_at_ms);
  });

  it('asks again with the next event when the shell refused the read, and stays on what it holds', async () => {
    const dashboard = await dashboardOf();
    const refused = new Error('the shell has no dashboard yet');
    const { store, asked } = await storeAsking(() => Promise.reject(refused));

    store.dispatch({ kind: 'dashboard', dashboard: without(dashboard) });
    await settled();
    store.dispatch({ kind: 'dashboard', dashboard: without(later(dashboard)) });
    await settled();

    expect(asked).toHaveBeenCalledTimes(2);
    expect(store.getState().dashboard).toBeNull();
  });

  it('asks when the page missed the event that carried the list of a new revision', async () => {
    const dashboard = await dashboardOf();
    const first = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard });
    const newer = later({ ...dashboard, models_revision: (dashboard.models_revision ?? 0) + 1 });
    const { store, asked } = await storeAsking(() => Promise.resolve(newer), first);

    // the event with the new list was lost; the next one has none
    store.dispatch({ kind: 'dashboard', dashboard: without(later(newer)) });
    expect(asked).toHaveBeenCalledTimes(1);
    expect(store.getState().dashboard?.models_revision, 'the page shows the document it has meanwhile').toBe(dashboard.models_revision);

    await settled();
    expect(store.getState().dashboard?.models_revision).toBe(newer.models_revision);
  });

  it('never asks while the events carry their list or name the list it holds', async () => {
    const dashboard = await dashboardOf();
    const { store, asked } = await storeAsking(() => Promise.resolve(dashboard));

    store.dispatch({ kind: 'dashboard', dashboard });
    store.dispatch({ kind: 'dashboard', dashboard: without(later(dashboard)) });
    store.dispatch({ kind: 'dashboard', dashboard: without(later(dashboard, 2000)) });
    await settled();

    expect(asked).not.toHaveBeenCalled();
  });
});
