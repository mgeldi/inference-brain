import { describe, expect, it } from 'vitest';

import type { Dashboard } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import type { ScenarioName } from '../../api/fixtureOptions';
import { borrowerHoldsGpu, describeLive, liveStateOf, resumeAfterLease } from '../../app/liveState';
import { createI18n, type Language } from '../../i18n';
import { headOf } from './headModel';
import { gpuMemoryOf } from './homeData';
import { stripOf } from './stripModel';

// LB1: a lease whose borrower is a coordinator. Its children hold the card, none of the daemon's own
// models is loaded, and the daemon's transition record still names the model last asked for. The
// start page says the lease first, shows that model apart as "not loaded", and books what the
// borrower's processes hold as the loan, not as other apps.

type Process = NonNullable<Dashboard['gpu']>['processes'][number];

async function scenarioOf(name: ScenarioName, change: (dashboard: Dashboard) => Dashboard = (dashboard) => dashboard) {
  const scenario = await loadScenario(name);
  if (scenario.dashboard === null) throw new Error(`${name} has no dashboard`);
  const dashboard = change(scenario.dashboard);
  const live = liveStateOf({ connection: scenario.connection, dashboard, product: scenario.product });
  return { scenario, dashboard, live };
}

/** The dashboard with the daemon's own model loaded beside the lease. */
const withModelLoaded = (dashboard: Dashboard): Dashboard => ({
  ...dashboard,
  status: { ...dashboard.status, model: dashboard.status.transition?.requested_model ?? null },
});

async function headOfScenario(name: ScenarioName, language: Language = 'en', change?: (dashboard: Dashboard) => Dashboard) {
  const { scenario, dashboard, live } = await scenarioOf(name, change);
  const head = headOf({ live, dashboard, product: scenario.product, daemonStopped: false, nowMs: dashboard.sampled_at_ms ?? 0 }, createI18n(language));
  return { head, live, dashboard, product: scenario.product };
}

describe('the head while a borrower holds the card and none of the daemon\'s models is loaded', () => {
  it('says the lease first, and the model last asked for apart, as not loaded', async () => {
    const { head, live } = await headOfScenario('borrower');

    expect(borrowerHoldsGpu(live)).toBe(true);
    expect(head.title).toBe('GPU lent to voice-agent');
    expect(head.label).toBe('GPU lent');
    expect(head.secondary).toBe('Last requested: Aster 35B-A3B · not loaded');
    // The borrower is in the title; the state line keeps the time, not the borrower twice.
    expect(head.facts).toHaveLength(1);
    expect(head.facts[0]).toMatch(/^for \d+\u00A0min$/);
    expect(head.actions).toEqual(['takeBack']);
  });

  it('says the same in German', async () => {
    const { head } = await headOfScenario('borrower', 'de');

    expect(head.title).toBe('GPU an voice-agent verliehen');
    expect(head.label).toBe('GPU verliehen');
    expect(head.secondary).toBe('Zuletzt angefordert: Aster 35B-A3B · nicht geladen');
  });

  it('never reads the model of the transition record as the title', async () => {
    for (const language of ['en', 'de'] as const) {
      for (const name of ['borrower'] as const) {
        const { head, live } = await headOfScenario(name, language);

        expect(live.model?.name, 'the record still names it').toBe('Aster 35B-A3B');
        expect(head.title, `${name} ${language}`).not.toContain('Aster');
        expect([head.label, ...head.facts].join(' '), `${name} ${language}`).not.toContain('Aster');
      }
    }
  });

  it('names no model at all when the daemon was never asked for one', async () => {
    const { head } = await headOfScenario('borrower', 'en', (dashboard) => ({
      ...dashboard,
      status: {
        ...dashboard.status,
        transition: { ...dashboard.status.transition, requested_model: null, active_model: null, action: null } as Dashboard['status']['transition'],
      },
    }));

    expect(head.title).toBe('GPU lent to voice-agent');
    expect(head.secondary).toBeNull();
  });

  it('lists every borrower once, and says only "GPU lent" when the lease names none', async () => {
    const twoLeases = await headOfScenario('borrower', 'en', (dashboard) => {
      const first = dashboard.status.lease.holders[0];
      if (first === undefined) throw new Error('no holder');
      const holders = [first, { ...first, id: 'l2', pid: 5100 }, { ...first, id: 'l3', pid: 5200, holder: 'render-job' }];
      return { ...dashboard, status: { ...dashboard.status, lease: { ...dashboard.status.lease, holders } } };
    });
    const unnamed = await headOfScenario('borrower', 'en', (dashboard) => ({
      ...dashboard,
      status: { ...dashboard.status, lease: { ...dashboard.status.lease, holders: [] } },
    }));

    expect(twoLeases.head.title).toBe('GPU lent to voice-agent and render-job');
    expect(unnamed.live.kind).toBe('lent');
    expect(unnamed.head.title).toBe('GPU lent');
  });

  it('draws no row of a running model, and no served model name', async () => {
    const { scenario, dashboard, live } = await scenarioOf('borrower');
    const i18n = createI18n('en');
    const head = headOf({ live, dashboard, product: scenario.product, daemonStopped: false, nowMs: dashboard.sampled_at_ms ?? 0 }, i18n);

    const strip = stripOf(
      { live, dashboard, head, history: null, requests: [], nowMs: dashboard.sampled_at_ms ?? 0, speedNotReported: false },
      i18n,
    );

    expect(strip).toBeNull();
  });
});

describe('the head while the daemon\'s own model is loaded and the card is lent', () => {
  it('keeps today\'s: the model is the title, the lease is a fact', async () => {
    const { head, live } = await headOfScenario('lease', 'en', withModelLoaded);

    expect(borrowerHoldsGpu(live)).toBe(false);
    expect(head.title).toBe('Aster 35B-A3B');
    expect(head.label).toBe('GPU lent');
    expect(head.facts[0]).toBe('to render-job');
    expect(head.facts[1]).toMatch(/^for \d+\u00A0min$/);
    expect(head.secondary).toBeNull();
  });

  it('and the card names the model with the holder, as it did', async () => {
    const { live } = await scenarioOf('lease', withModelLoaded);

    expect(describeLive(live, createI18n('en'))).toEqual({ name: 'Aster 35B-A3B', state: 'GPU lent', detail: 'GPU lent · render-job' });
  });
});

describe('the sidebar card of a borrower that holds the card', () => {
  it('names the lease as the card\'s name and the model last asked for as its detail', async () => {
    const { live } = await scenarioOf('borrower');

    expect(describeLive(live, createI18n('en'))).toEqual({
      name: 'GPU lent to voice-agent',
      state: 'GPU lent',
      detail: 'Last requested: Aster 35B-A3B · not loaded',
    });
    expect(describeLive(live, createI18n('de'))).toEqual({
      name: 'GPU an voice-agent verliehen',
      state: 'GPU verliehen',
      detail: 'Zuletzt angefordert: Aster 35B-A3B · nicht geladen',
    });
  });

  it('keeps every other state\'s card as it was', async () => {
    const english = createI18n('en');
    const ready = await scenarioOf('ready');
    const stopped = await scenarioOf('stopped-by-user');

    expect(describeLive(ready.live, english).name).toBe('Swift 1.5 IQ3_S');
    expect(describeLive(stopped.live, english).detail).toBe('Stopped · on purpose');
    expect(ready.live.lent).toBeNull();
  });
});

describe('what the borrower holds on the card', () => {
  const process = (pid: number, used_mib: number, lease_holder?: string): Process => ({
    pid,
    name: `p${String(pid)}`,
    used_mib,
    is_model: false,
    ...(lease_holder === undefined ? {} : { lease_holder }),
  });

  /** The borrower scenario with exactly these processes on the card. */
  async function memoryOf(processes: readonly Process[], holders?: readonly { id: string; holder: string; pid: number }[]) {
    const { dashboard } = await scenarioOf('borrower', (base) => {
      if (base.gpu === null) throw new Error('no board');
      const used = processes.reduce((sum, row) => sum + row.used_mib, 0);
      const first = base.status.lease.holders[0];
      if (first === undefined) throw new Error('no holder');
      const lease = holders === undefined ? base.status.lease : { ...base.status.lease, holders: holders.map((holder) => ({ ...first, ...holder })) };
      return { ...base, status: { ...base.status, lease }, gpu: { ...base.gpu, memory_used_mib: used, processes: [...processes] } };
    });
    return gpuMemoryOf(dashboard);
  }

  it('is one loan of the engine and the speech process, which the coordinator\'s lease did not name', async () => {
    const { dashboard } = await scenarioOf('borrower');
    const memory = gpuMemoryOf(dashboard);

    // The coordinator (pid 5000) holds nothing; its engine (21268) and its speech process (5686) do.
    expect(dashboard.gpu?.processes.some((row) => row.pid === 5000)).toBe(false);
    expect(memory?.loans).toEqual([{ holder: 'voice-agent', mib: 21268 + 5686 }]);
    expect(memory?.modelMib).toBe(0);
    // The desktop's own processes stay "others": 512 + 256 + 256.
    expect(memory?.othersMib).toBe(1024);
  });

  it('counts two children of one holder as one loan', async () => {
    const memory = await memoryOf([process(1, 3000, 'voice-agent'), process(2, 2000, 'voice-agent')]);

    expect(memory?.loans).toEqual([{ holder: 'voice-agent', mib: 5000 }]);
    expect(memory?.othersMib).toBe(0);
  });

  it('leaves a process of nobody to the others, whatever it is called', async () => {
    const memory = await memoryOf([
      { ...process(1, 3000, 'voice-agent'), name: 'engine' },
      // Named like the holder, not marked by the daemon and not its PID: not its loan.
      { ...process(2, 700), name: 'voice-agent' },
      process(3, 300),
    ]);

    expect(memory?.loans).toEqual([{ holder: 'voice-agent', mib: 3000 }]);
    expect(memory?.othersMib).toBe(1000);
  });

  it('keeps the loans of two holders apart and counts nothing twice', async () => {
    const memory = await memoryOf(
      [process(1, 3000, 'voice-agent'), process(2, 2000, 'render-job'), process(3, 100)],
      [
        { id: 'l1', holder: 'voice-agent', pid: 5000 },
        { id: 'l2', holder: 'render-job', pid: 5100 },
        // A second lease of the same holder: the same processes, the same loan.
        { id: 'l3', holder: 'voice-agent', pid: 5200 },
      ],
    );

    expect(memory?.loans).toEqual([
      { holder: 'voice-agent', mib: 3000 },
      { holder: 'render-job', mib: 2000 },
    ]);
    expect(memory?.othersMib).toBe(100);
  });

  it('reads the holder\'s own process by its PID from a daemon that marks nothing', async () => {
    const memory = await memoryOf([process(5000, 8192), process(100, 512)]);

    expect(memory?.loans).toEqual([{ holder: 'voice-agent', mib: 8192 }]);
    expect(memory?.othersMib).toBe(512);
  });

  it('does not take a process the daemon gave to another holder for the PID match', async () => {
    const memory = await memoryOf([process(5000, 8192, 'render-job')]);

    expect(memory?.loans).toEqual([]);
    expect(memory?.othersMib).toBe(8192);
  });

  it('has no loan when nothing is lent', async () => {
    const { dashboard } = await scenarioOf('ready');

    expect(gpuMemoryOf(dashboard)?.loans).toEqual([]);
  });
});

describe('what the lease cards promise for afterwards (rc17 review)', () => {
  it('promises no model while the borrower holds the card and none of the daemon’s models was loaded', async () => {
    const { dashboard, live } = await scenarioOf('borrower');
    expect(resumeAfterLease(dashboard, live)).toEqual({ kind: 'none' });
  });

  it('names the model the daemon itself means to restore, by its display name', async () => {
    const { dashboard, live } = await scenarioOf('borrower');
    const row = dashboard.models.models[0];
    if (row === undefined) throw new Error('the scenario lists no model');
    const resuming: Dashboard = { ...dashboard, status: { ...dashboard.status, lease: { ...dashboard.status.lease, resume: { model: row.key, need_mib: 1, free_mib: null, stable_ms: 0 } } } };
    expect(resumeAfterLease(resuming, live)).toEqual({ kind: 'model', name: row.display_name === '' ? row.key : row.display_name });
  });
});
