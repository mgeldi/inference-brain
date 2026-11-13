import { describe, expect, it } from 'vitest';

import { loadScenario, type Scenario } from '../../api/fixtureData';
import type { Dashboard } from '../../api';
import { gpuMemoryOf } from '../../screens/home/homeData';
import {
  cpuLabel,
  TIGHT_FILL,
  fillOf,
  freeGb,
  isTight,
  resourcesOf,
  segmentPcts,
  type ResourcePool,
} from '../resources';

/** The dashboard of a scenario that has one (only `daemon-gone` has none). */
function dashboardOf(scenario: Scenario): Dashboard {
  if (scenario.dashboard === null) throw new Error('this scenario plays a dashboard');
  return scenario.dashboard;
}

const readyScenario = await loadScenario('ready');
const ready = dashboardOf(readyScenario);
const product = readyScenario.product;
const MIB = 1024;

/** The dashboard of the `ready` scenario, with `change` made to it, as a daemon of that moment. */
function of(change: (dashboard: Dashboard) => void): Dashboard {
  const dashboard = structuredClone(ready);
  change(dashboard);
  return dashboard;
}

/** The board of the scenario, moved: the two numbers every case of the card shares. */
function board(usedMib: number, modelMib = 16384): Dashboard {
  return of((dashboard) => {
    if (dashboard.gpu === null) return;
    dashboard.gpu.memory_used_mib = usedMib;
    dashboard.gpu.model_memory_mib = modelMib;
  });
}

/** The machine's figures of the scenario, moved. */
function machine(usedMib: number | null, totalMib: number | null = 94208): Dashboard {
  return of((dashboard) => {
    dashboard.host = {
      cpu_power_w: 20,
      cpu_source: 'hwmon',
      memory_total_mib: totalMib,
      memory_used_mib: usedMib,
    };
  });
}

const pool = (usedGb: number, totalGb: number, modelGb: number, otherGb: number, wholeUse = true, loanGb = 0, loanHolders: readonly string[] = []): ResourcePool => ({
  usedGb,
  totalGb,
  modelGb,
  modelKnown: true,
  loanGb,
  loanHolders,
  otherGb,
  wholeUse,
});

describe('the meter of the sidebar', () => {
  it('keeps unavailable process RAM distinct from a measured zero', () => {
    const unknown = of((dashboard) => {
      if (dashboard.gpu === null) throw new Error('board fixture');
      dashboard.gpu.model_pid = 4242;
      dashboard.gpu.model_rss_mib = null;
    });
    expect(resourcesOf(unknown, product).ram?.modelKnown).toBe(false);
    const measured = of((dashboard) => {
      if (dashboard.gpu === null) throw new Error('board fixture');
      dashboard.gpu.model_rss_mib = 0;
    });
    expect(resourcesOf(measured, product).ram?.modelKnown).toBe(true);
  });
  it('draws the attributed share as the model’s where the host lists no per-process memory (WDDM)', () => {
    const wddm = of((dashboard) => {
      if (dashboard.gpu === null) throw new Error('board fixture');
      dashboard.gpu.model_pid = 4242;
      dashboard.gpu.model_memory_mib = null;
      dashboard.gpu.model_rss_mib = null;
      dashboard.gpu.model_share_mib = 15 * MIB;
      dashboard.gpu.model_share_source = 'load_rise';
      dashboard.gpu.model_ram_share_mib = 4 * MIB;
      dashboard.gpu.model_ram_share_source = 'load_rise';
      dashboard.host = { cpu_power_w: null, cpu_source: null, memory_total_mib: 94208, memory_used_mib: 20 * MIB };
    });
    const resources = resourcesOf(wddm, product);
    // 17 GB in use: 15 the model's, 2 the other programs'; the head figure and the parts are one sum.
    expect(resources.gpu).toEqual(pool(17, 32, 15, 2));
    expect(resources.ram).toEqual(pool(20, 92, 4, 16));
  });
  it('splits the card into the model and the other programs, as the board reports them', () => {
    const gpu = resourcesOf(ready, product).gpu;

    // The scenario's board: 17 408 MiB used of 32 768, the model's process holding 16 384.
    expect(gpu).toEqual(pool(17, 32, 16, 1));
    expect(fillOf(gpu)).toBeCloseTo(17 / 32, 10);
    expect(freeGb(gpu)).toBeCloseTo(15, 10);
    expect(isTight(gpu)).toBe(false);
  });

  it('gives a borrowed card its own part, the loan, and not to the model or the other programs', async () => {
    const lease = dashboardOf(await loadScenario('lease'));
    const gpu = resourcesOf(lease, readyScenario.product).gpu;

    // The `lease` board: 9 216 MiB used, no process of the model on the card; the lease holder's
    // process holds 8 192 of it, the desktop's own 1 024 stay with the other programs.
    expect(gpu).toEqual(pool(9, 32, 0, 1, true, 8, ['render-job']));
    expect(segmentPcts(gpu)).toEqual({ modelPct: 0, loanPct: 25, otherPct: 3.125 });
  });

  it('sums what every marked process of a holder holds into one loan, as the start page does', async () => {
    const borrower = dashboardOf(await loadScenario('borrower'));
    const gpu = resourcesOf(borrower, readyScenario.product).gpu;

    // The `borrower` board: 27 978 MiB used. Two processes carry the holder's mark (21 268 and
    // 5 686 MiB, an engine and a speech process), three belong to nobody: 1 024 MiB.
    expect(gpu?.loanHolders).toEqual(['voice-agent']);
    expect(gpu?.loanGb).toBeCloseTo((21268 + 5686) / MIB, 10);
    expect(gpu?.modelGb).toBe(0);
    expect(gpu?.otherGb).toBeCloseTo(1024 / MIB, 10);
    // The three parts add up to the use, and the loan is the very figure the memory card books.
    expect((gpu?.modelGb ?? 0) + (gpu?.loanGb ?? 0) + (gpu?.otherGb ?? 0)).toBeCloseTo(gpu?.usedGb ?? 0, 10);
    expect(gpu?.loanGb).toBeCloseTo(
      (gpuMemoryOf(borrower)?.loans ?? []).reduce((sum, loan) => sum + loan.mib, 0) / MIB,
      10,
    );
  });

  it('names every borrower and counts nothing twice when two apps hold the card', () => {
    const two = of((dashboard) => {
      if (dashboard.gpu === null) return;
      dashboard.status.lease.holders = [
        { id: 'l1', holder: 'render-job', pid: 7000, reason: 'a', since_ms: 1 },
        { id: 'l2', holder: 'voice-agent', pid: 7100, reason: 'b', since_ms: 2 },
      ];
      dashboard.gpu.memory_used_mib = 17408 + 4096 + 2048;
      dashboard.gpu.processes = [
        ...dashboard.gpu.processes,
        { pid: 7001, name: 'a', used_mib: 4096, is_model: false, lease_holder: 'render-job' },
        { pid: 7101, name: 'b', used_mib: 2048, is_model: false, lease_holder: 'voice-agent' },
      ];
    });
    const gpu = resourcesOf(two, product).gpu;

    expect(gpu?.loanHolders).toEqual(['render-job', 'voice-agent']);
    expect(gpu?.loanGb).toBe(6);
    expect(gpu?.modelGb).toBe(16);
  });

  it('leaves the bar as it was where nothing is lent', () => {
    const gpu = resourcesOf(ready, product).gpu;

    expect(gpu?.loanGb).toBe(0);
    expect(gpu?.loanHolders).toEqual([]);
    expect(segmentPcts(gpu).loanPct).toBe(0);
    // The machine's memory is never lent: its pool has no loan, lease or not.
    expect(resourcesOf(ready, product).ram?.loanGb).toBe(0);
  });

  it('never lets the loan take more than is left of the card once the model has its part', () => {
    const odd = of((dashboard) => {
      if (dashboard.gpu === null) return;
      dashboard.gpu.memory_used_mib = 10240;
      dashboard.gpu.model_memory_mib = 6144;
      dashboard.status.lease.holders = [{ id: 'l1', holder: 'render-job', pid: 7000, reason: 'a', since_ms: 1 }];
      dashboard.gpu.processes = [{ pid: 7001, name: 'a', used_mib: 8192, is_model: false, lease_holder: 'render-job' }];
    });
    const gpu = resourcesOf(odd, product).gpu;

    expect(gpu?.modelGb).toBe(6);
    expect(gpu?.loanGb).toBe(4);
    expect(gpu?.otherGb).toBe(0);
  });

  it('is tight when other programs hold 92 % of its own size, and not one MiB under it', () => {
    expect(TIGHT_FILL).toBe(0.92);
    const total = 32768;
    const at = Math.ceil(total * TIGHT_FILL);

    expect(isTight(resourcesOf(board(at, 0), product).gpu)).toBe(true);
    expect(isTight(resourcesOf(board(at - 1, 0), product).gpu)).toBe(false);
    expect(freeGb(resourcesOf(board(at, 0), product).gpu)).toBeCloseTo(32 - at / MIB, 10);
  });

  it('is never tight because the model that runs fills the card', () => {
    // Strata fills the card with its expert cache on purpose: 31 of 32 GiB in use, 29 of them the model's.
    expect(isTight(resourcesOf(board(31 * MIB, 29 * MIB), product).gpu)).toBe(false);
    // Other programs that hold 92 % beside a small model are what leaves no room.
    expect(isTight(resourcesOf(board(31 * MIB, MIB), product).gpu)).toBe(true);
  });

  it('is not tight on a WDDM board the engine fills, and draws the model by the share the daemon attributed', async () => {
    // `windows`: the installed daemon's board on Windows, `nvidia-smi` under WDDM, with the card
    // filled by the Strata engine that runs. The sidebar said "Tight: only 1.8 GB free", and later
    // drew the engine's memory grey ("Still nothing is blue").
    const windows = dashboardOf(await loadScenario('windows'));
    const gpu = resourcesOf(windows, product).gpu;
    expect(fillOf(gpu)).toBeGreaterThan(TIGHT_FILL);
    expect(gpu?.modelKnown).toBe(true);
    expect(gpu?.modelGb).toBeCloseTo(28_500 / MIB, 10);
    expect(gpu?.otherGb).toBeCloseTo((30_822 - 28_500) / MIB, 10);
    expect(isTight(gpu)).toBe(false);
  });

  it('names the machine’s memory by the host’s own figures, the model’s share from the board', () => {
    const ram = resourcesOf(ready, product).ram;

    // The scenario: 92 GiB installed, 58 470 MiB in use, the model's processes holding 2 048 of it.
    expect(ram?.usedGb).toBeCloseTo(58470 / MIB, 10);
    expect(ram?.totalGb).toBeCloseTo(95862 / MIB, 10);
    expect(ram?.modelGb).toBe(2);
    expect(ram?.otherGb).toBeCloseTo((58470 - 2048) / MIB, 10);
    expect(ram?.wholeUse).toBe(true);
    expect(isTight(ram)).toBe(false);
  });

  it('is tight at 92 % of the machine’s memory too, the model’s own 2 GiB beside it', () => {
    const used = Math.ceil(94208 * TIGHT_FILL) + 2048;
    const ram = resourcesOf(machine(used), product).ram;

    expect(isTight(ram)).toBe(true);
    expect(freeGb(ram)).toBeCloseTo(92 - used / MIB, 10);
  });

  it('shows nothing for a card the daemon could not read, and keeps the machine’s memory', () => {
    const unreadable = resourcesOf(
      of((dashboard) => {
        if (dashboard.gpu === null) return;
        dashboard.gpu.available = false;
        dashboard.gpu.memory_total_mib = null;
        dashboard.gpu.memory_used_mib = null;
        dashboard.gpu.model_memory_mib = null;
      }),
      product,
    );

    expect(unreadable.gpu).toBeNull();
    expect(fillOf(unreadable.gpu)).toBeNull();
    expect(isTight(unreadable.gpu)).toBe(false);
    expect(freeGb(unreadable.gpu)).toBeNull();
    expect(unreadable.ram?.usedGb).toBeCloseTo(58470 / MIB, 10);
    // The board that cannot be read names nothing: the meter says so in words, in place of a name.
    expect(unreadable.gpuName).toBeNull();
  });

  it('says no name for a readable board whose driver names nothing, and keeps the threads', () => {
    const resources = resourcesOf(
      of((dashboard) => {
        if (dashboard.gpu === null) return;
        dashboard.gpu.name = '';
      }),
      product,
    );

    expect(resources.gpuName).toBeNull();
    expect(resources.threads).toBe(16);
  });

  it('draws the model’s part alone when the host reports no use, and calls it nothing near its end', () => {
    const noUse = resourcesOf(machine(null), product).ram;

    expect(noUse).not.toBeNull();
    expect(noUse?.wholeUse).toBe(false);
    expect(noUse?.modelGb).toBe(2);
    expect(noUse?.usedGb).toBe(2);
    expect(noUse?.totalGb).toBe(92);
    // An unmeasured use is never a tight one.
    expect(isTight(noUse)).toBe(false);
  });

  it('has no machine pool at all when no size is named', () => {
    const bare = structuredClone(product);
    bare.hardware.memory_bytes = null;

    expect(resourcesOf(machine(null, null), bare).ram).toBeNull();
  });

  it('never lets the other programs’ part go under zero', () => {
    const odd = resourcesOf(board(4096, 8192), product).gpu;

    expect(odd?.modelGb).toBe(4);
    expect(odd?.otherGb).toBe(0);
  });

  it('fills the bar with the model first and the rest beside it, never past the track', () => {
    expect(segmentPcts(pool(16, 32, 12, 4))).toEqual({ modelPct: 37.5, loanPct: 0, otherPct: 12.5 });
    expect(segmentPcts(pool(16, 32, 8, 2, true, 6, ['a']))).toEqual({ modelPct: 25, loanPct: 18.75, otherPct: 6.25 });
    // Past the pool's own size the two parts share out the bar, as every rail of the app does:
    // the whole of it is what stands on the card, and a segment is never cut off.
    const over = segmentPcts(pool(48, 32, 40, 8));
    expect(over.modelPct).toBeCloseTo((40 / 48) * 100, 6);
    expect(over.otherPct).toBeCloseTo((8 / 48) * 100, 6);
    expect(over.modelPct + over.otherPct).toBeCloseTo(100, 6);
    expect(segmentPcts(null)).toEqual({ modelPct: 0, loanPct: 0, otherPct: 0 });
  });
});

describe('the processor as a person reads it (rc15)', () => {
  it('drops the marks, the clock, the core count and the Processor word', () => {
    expect(cpuLabel('AMD Ryzen 7 9800X3D 8-Core Processor')).toBe('AMD Ryzen 7 9800X3D');
    expect(cpuLabel('Intel(R) Core(TM) i7-8700 CPU @ 3.20GHz')).toBe('Intel Core i7-8700');
    expect(cpuLabel('12th Gen Intel(R) Core(TM) i7-12700K')).toBe('12th Gen Intel Core i7-12700K');
    expect(cpuLabel('AMD Ryzen 7 7840HS w/ Radeon 780M Graphics')).toBe('AMD Ryzen 7 7840HS');
    expect(cpuLabel('AMD EPYC 9654 96-Core Processor')).toBe('AMD EPYC 9654');
  });

  it('keeps a name the rules know nothing of, and never empties one', () => {
    expect(cpuLabel('Synthetic test CPU')).toBe('Synthetic test CPU');
    expect(cpuLabel('Processor')).toBe('Processor');
  });

  it('reads the name from the hardware inventory, and none where it names none', () => {
    expect(resourcesOf(ready, product).cpuName).toBe('AMD Ryzen 7 9800X3D');
    const unnamed = { ...product, hardware: { ...product.hardware, cpu_name: null } };
    expect(resourcesOf(ready, unnamed).cpuName).toBeNull();
  });
});
