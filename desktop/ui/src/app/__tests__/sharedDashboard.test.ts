import { describe, expect, it, vi } from 'vitest';

import { createFixtureApi } from '../../api/fixtureApi';
import { loadScenario } from '../../api/fixtureData';
import { parseFixtureOptions } from '../../api/fixtureOptions';
import type { Dashboard, JobSnapshot, ProductSnapshot } from '../../api';
import { INITIAL_STATE, createStore, reduce, type AppState } from '../store';

// The shell sends a whole new document every second and the page parses it into a new tree. The
// store keeps what did not change as the objects it already holds (`lib/share.ts`), so that what
// reads one part of the dashboard renders for that part. The content of the state is what was sent.

const copy = <T>(value: T): T => structuredClone(value);

async function scenarioOf(name: 'ready' | 'many-models') {
  const scenario = await loadScenario(name);
  if (scenario.dashboard === null) throw new Error('the scenario has no dashboard');
  return { dashboard: scenario.dashboard, product: scenario.product };
}

/** The dashboard as a poll after it would parse it: the same values in a tree of new objects, a second later. */
function tickOf(dashboard: Dashboard, change: (next: Dashboard) => void = () => undefined): Dashboard {
  const next = copy(dashboard);
  next.sampled_at_ms = (dashboard.sampled_at_ms ?? 0) + 1000;
  change(next);
  return next;
}

const heard = (state: AppState, dashboard: Dashboard): AppState => reduce(state, { kind: 'dashboard', dashboard });

describe('the store keeps the parts of the dashboard that did not change', () => {
  it('keeps every part but the one that moved when only the GPU changes', async () => {
    const { dashboard } = await scenarioOf('ready');
    const first = heard(INITIAL_STATE, dashboard);
    const arrived = tickOf(dashboard, (next) => {
      if (next.gpu !== null) next.gpu.memory_used_mib = (next.gpu.memory_used_mib ?? 0) + 512;
    });

    const second = heard(first, arrived);

    expect(second.dashboard).toEqual(arrived);
    expect(second.dashboard).not.toBe(first.dashboard);
    expect(second.dashboard?.models).toBe(first.dashboard?.models);
    expect(second.dashboard?.models.models).toBe(first.dashboard?.models.models);
    expect(second.dashboard?.status).toBe(first.dashboard?.status);
    expect(second.dashboard?.events).toBe(first.dashboard?.events);
    expect(second.dashboard?.telemetry).toBe(first.dashboard?.telemetry);
    expect(second.dashboard?.energy).toBe(first.dashboard?.energy);
    expect(second.dashboard?.gpu).not.toBe(first.dashboard?.gpu);
    expect(second.dashboard?.gpu?.memory_used_mib).toBe((dashboard.gpu?.memory_used_mib ?? 0) + 512);
  });

  it('keeps all of it but the clock when only the clock moves, however new the tree is', async () => {
    const { dashboard } = await scenarioOf('ready');
    const first = heard(INITIAL_STATE, dashboard);

    const second = heard(first, tickOf(dashboard));

    expect(second.dashboard?.sampled_at_ms).toBe((dashboard.sampled_at_ms ?? 0) + 1000);
    for (const part of Object.keys(dashboard) as (keyof Dashboard)[]) {
      if (part === 'sampled_at_ms') continue;
      expect(second.dashboard?.[part], part).toBe(first.dashboard?.[part]);
    }
  });

  it('is the same state when the dashboard holds what the page already holds, and tells nobody', async () => {
    const { dashboard } = await scenarioOf('ready');
    const first = heard(INITIAL_STATE, dashboard);
    const store = createStore(await createFixtureApi(parseFixtureOptions('?scenario=ready')), first);
    const heardOf = vi.fn();
    store.subscribe(heardOf);

    store.dispatch({ kind: 'dashboard', dashboard: copy(dashboard) });

    expect(reduce(first, { kind: 'dashboard', dashboard: copy(dashboard) })).toBe(first);
    expect(store.getState()).toBe(first);
    expect(heardOf).not.toHaveBeenCalled();
  });

  it('keeps the rows that did not change when one row does, and gives the one that did its new values', async () => {
    const { dashboard } = await scenarioOf('many-models');
    const first = heard(INITIAL_STATE, dashboard);
    const rows = first.dashboard?.models.models ?? [];
    expect(rows.length).toBeGreaterThan(100);
    const arrived = tickOf(dashboard, (next) => {
      const row = next.models.models[40];
      if (row !== undefined) row.display_name = `${row.display_name} (renamed)`;
    });

    const second = heard(first, arrived).dashboard;

    expect(second?.models.models).not.toBe(rows);
    expect(second?.models.models).toHaveLength(rows.length);
    expect(second?.models.models[40]?.display_name).toContain('(renamed)');
    expect(second?.models.models[40]).not.toBe(rows[40]);
    const sameRows = (second?.models.models ?? []).filter((row, index) => row === rows[index]);
    expect(sameRows).toHaveLength(rows.length - 1);
    expect(second?.status).toBe(first.dashboard?.status);
  });

  it('keeps the rows that stayed when a model is added at the top of the list', async () => {
    const { dashboard } = await scenarioOf('ready');
    const first = heard(INITIAL_STATE, dashboard);
    const rows = first.dashboard?.models.models ?? [];
    const added = copy(rows[0]);
    if (added === undefined) throw new Error('the scenario has no model');
    added.key = 'a-new-model';
    const arrived = tickOf(dashboard, (next) => {
      next.models.models = [added, ...next.models.models];
    });

    const second = heard(first, arrived).dashboard;

    expect(second?.models.models).toHaveLength(rows.length + 1);
    expect(second?.models.models[0]?.key).toBe('a-new-model');
    rows.forEach((row, index) => {
      expect(second?.models.models[index + 1], row.key).toBe(row);
    });
  });

  it('keeps the model list when only the status changes, and says the status it was sent', async () => {
    const { dashboard } = await scenarioOf('ready');
    const first = heard(INITIAL_STATE, dashboard);

    const second = heard(first, tickOf(dashboard, (next) => {
      next.status.state = 'stopped';
    }));

    expect(second.dashboard?.status.state).toBe('stopped');
    expect(second.dashboard?.status).not.toBe(first.dashboard?.status);
    expect(second.dashboard?.models).toBe(first.dashboard?.models);
  });

  it('drops a late dashboard as before and leaves what it holds alone', async () => {
    const { dashboard } = await scenarioOf('ready');
    const first = heard(INITIAL_STATE, tickOf(dashboard));

    expect(heard(first, dashboard)).toBe(first);
  });
});

describe('the store keeps the parts of the product snapshot that did not change', () => {
  const snapshotOf = (product: ProductSnapshot, progress: number): ProductSnapshot => {
    const next = copy(product);
    const [job] = next.jobs;
    if (job === undefined) throw new Error('the scenario has no job');
    next.jobs = [{ ...job, progress, downloaded_bytes: Math.round((job.total_bytes ?? 0) * progress) }];
    return next;
  };

  it('keeps the catalog, the hardware and the runtimes while a job moves', async () => {
    const { product } = await scenarioOf('ready');
    const first = reduce(INITIAL_STATE, { kind: 'product', snapshot: product });
    const arrived = snapshotOf(product, 0.5);

    const second = reduce(first, { kind: 'product', snapshot: arrived });

    expect(second.product).toEqual(arrived);
    expect(second.product?.jobs).not.toBe(first.product?.jobs);
    expect(second.product?.jobs[0]?.progress).toBe(0.5);
    expect(second.product?.catalog).toBe(first.product?.catalog);
    expect(second.product?.hardware).toBe(first.product?.hardware);
    expect(second.product?.runtimes).toBe(first.product?.runtimes);
    expect(second.product?.paths).toBe(first.product?.paths);
  });

  it('keeps the jobs that did not move when one does', async () => {
    const { product } = await scenarioOf('ready');
    const [job] = product.jobs;
    if (job === undefined) throw new Error('the scenario has no job');
    const other: JobSnapshot = { ...job, id: 'job-0002', label: 'Download another model', progress: 0.1 };
    const first = reduce(INITIAL_STATE, { kind: 'product', snapshot: { ...product, jobs: [job, other] } });

    const second = reduce(first, { kind: 'product', snapshot: { ...copy(product), jobs: [{ ...job, progress: 0.9 }, copy(other)] } });

    expect(second.product?.jobs[0]?.progress).toBe(0.9);
    expect(second.product?.jobs[1]).toBe(first.product?.jobs[1]);
  });

  it('is the same state when the snapshot holds what the page holds', async () => {
    const { product } = await scenarioOf('ready');
    const first = reduce(INITIAL_STATE, { kind: 'product', snapshot: product });

    expect(reduce(first, { kind: 'product', snapshot: copy(product) })).toBe(first);
  });
});
