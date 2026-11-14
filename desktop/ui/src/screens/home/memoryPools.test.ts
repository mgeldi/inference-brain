// The arithmetic of the memory card's three bars (F7): what the card holds on the GPU, what the
// model holds in system memory, and what a streaming launch leaves on the disk. One scale for the
// three, so the bars can be read against each other. Nothing is invented: a figure the daemon does
// not report makes a bar absent, and a difference that would go below zero is absent too.
import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import type { ScenarioName } from '../../api/fixtureOptions';
import type { Dashboard } from '../../api';
import { gpuMemoryOf, memoryPoolsOf, rowOf } from './homeData';

const MIB = 1024;
const GIB = 1024 * MIB;
/** The fixture PC: 92 GiB of system memory, a 32 GiB card. */
const INSTALLED_MIB = (92 * GIB) / MIB;

/** The dashboard of a scenario that answers. */
async function scene(name: ScenarioName): Promise<Dashboard> {
  const { dashboard } = await loadScenario(name);
  if (dashboard === null) throw new Error(`${name} has no dashboard`);
  return dashboard;
}

/** `dashboard` with its GPU board rewritten. */
function board(dashboard: Dashboard, changes: Record<string, unknown>): Dashboard {
  return { ...dashboard, gpu: { ...dashboard.gpu, ...changes } } as Dashboard;
}

/** `dashboard` with the running model's row rewritten. */
function row(dashboard: Dashboard, changes: Record<string, unknown>): Dashboard {
  const key = dashboard.status.model;
  const models = dashboard.models.models.map((item) => (item.key === key ? { ...item, ...changes } : item));
  return { ...dashboard, models: { ...dashboard.models, models } };
}

describe('the three bars of the memory card', () => {
  it('reads the Strata fixture as 29 GB on the card, 48 GB in system memory, 12.4 GB measured on the disk (AA4)', async () => {
    const dashboard = await scene('strata');
    const pools = memoryPoolsOf(dashboard, gpuMemoryOf(dashboard), INSTALLED_MIB);
    expect(pools.ram?.modelMib).toBe((48 * GIB) / MIB);
    // This fixture's board answers the kernel's own mapping figures, so the disk row is the
    // measured 12.4 GiB of the 46 GiB mapped, not the 8 GiB the file's size would leave. The row
    // the daemon cannot measure is tested below, on a board that answers `null` for both keys.
    expect(pools.streamedMib).toBe(12_698);
    expect(pools.fileMib).toBe((85 * GIB) / MIB);
  });

  it('leaves the disk bar out for a model that stands whole on the card', async () => {
    const dashboard = await scene('resident');
    const pools = memoryPoolsOf(dashboard, gpuMemoryOf(dashboard), INSTALLED_MIB);
    // 22 GB on the card + 2 GB in memory is more than the 21.4 GB of the file: nothing streams.
    expect(pools.ram?.modelMib).toBe(2 * GIB / MIB);
    expect(pools.streamedMib).toBeNull();
  });

  it('leaves the system memory bar out when the daemon reports no figure', async () => {
    const dashboard = await scene('strata');
    // No measured figures either, which is what makes this the arithmetic's own path: the
    // row that needs all three figures, and has two.
    const pools = memoryPoolsOf(
      board(dashboard, { model_rss_mib: null, model_mapped_mib: null, model_disk_only_mib: null }),
      gpuMemoryOf(dashboard),
      INSTALLED_MIB,
    );
    expect(pools.ram).toBeNull();
    // The streamed part needs all three figures, so a board without the memory figure draws no disk bar.
    expect(pools.streamedMib).toBeNull();
  });

  it('draws no disk bar for a model whose file the daemon has not weighed', async () => {
    const dashboard = await scene('strata');
    // The unweighed file is the arithmetic's case: with the measured figures present the row
    // would stand on its own, so this board answers `null` for them, as a host that cannot read
    // `smaps` does.
    const pools = memoryPoolsOf(
      board(row(dashboard, { artifact_bytes: null }), { model_mapped_mib: null, model_disk_only_mib: null }),
      gpuMemoryOf(dashboard),
      INSTALLED_MIB,
    );
    expect(pools.fileMib).toBeNull();
    expect(pools.streamedMib).toBeNull();
    expect(pools.ram?.modelMib).toBe(48 * GIB / MIB);
  });

  it('never makes a negative of a file smaller than the memory it stands in', async () => {
    const dashboard = await scene('resident');
    const pools = memoryPoolsOf(row(dashboard, { artifact_bytes: 4 * GIB }), gpuMemoryOf(dashboard), INSTALLED_MIB);
    expect(pools.streamedMib).toBeNull();
  });

  it('keeps the GPU bar with its own figures when the card cannot be read', async () => {
    const dashboard = await scene('strata');
    // The card says nothing, and this board answers no mapping figures, which is the case
    // where the disk row is the arithmetic's and needs the card's figure to be drawn at all.
    const mute = board(dashboard, { model_mapped_mib: null, model_disk_only_mib: null });
    const pools = memoryPoolsOf(mute, null, INSTALLED_MIB);
    // The card says nothing: no disk bar (the GPU figure is one of the three), and the memory bar stands.
    expect(pools.streamedMib).toBeNull();
    expect(pools.ram?.modelMib).toBe((48 * GIB) / MIB);
  });

  it('sizes the memory bar by what the model holds when the host names no installed size', async () => {
    const dashboard = await scene('strata');
    const pools = memoryPoolsOf(dashboard, gpuMemoryOf(dashboard), null);
    expect(pools.ram?.installedMib).toBeNull();
    expect(pools.ram?.modelMib).toBe((48 * GIB) / MIB);
  });

  it('splits the memory in use into the model and the other apps, as the sidebar meter does (rc13)', async () => {
    const dashboard = await scene('strata');
    const used = (48 + 12) * GIB / MIB;
    const busy = { ...dashboard, host: { ...dashboard.host, memory_used_mib: used } } as Dashboard;
    const pools = memoryPoolsOf(busy, gpuMemoryOf(busy), INSTALLED_MIB);
    // The host has 60 GiB in use and the model holds 48: the other apps hold the 12 between.
    expect(pools.ram?.modelMib).toBe((48 * GIB) / MIB);
    expect(pools.ram?.othersMib).toBe((12 * GIB) / MIB);
    // A host that names no memory in use: the bar draws the model alone and invents no rest.
    const mute = { ...dashboard, host: { ...dashboard.host, memory_used_mib: null } } as Dashboard;
    expect(memoryPoolsOf(mute, gpuMemoryOf(mute), INSTALLED_MIB).ram?.othersMib).toBeNull();
  });

  it('takes the model row of the running model, not of the first of the list', async () => {
    const dashboard = await scene('strata');
    const running = rowOf(dashboard, dashboard.status.model);
    expect(running?.engine_family).toBe('strata');
    expect(memoryPoolsOf(dashboard, gpuMemoryOf(dashboard), INSTALLED_MIB).fileMib).toBe((85 * GIB) / MIB);
  });

  it('keeps the host\'s memory in use for the card, so a machine without a loaded model says used and installed (AA1)', async () => {
    // The daemon publishes `memory_used_mib` (FT1); the sidebar meter already draws it. The card
    // keeps the figure beside the model bar, and shows it alone when no model stands in memory.
    const idle = await scene('stopped-by-user');
    expect(memoryPoolsOf(idle, gpuMemoryOf(idle), INSTALLED_MIB).usedMib).toBe(56_422);
    const ready = await scene('ready');
    expect(memoryPoolsOf(ready, gpuMemoryOf(ready), INSTALLED_MIB).usedMib).toBe(58_470);
  });

  it('keeps no use figure for a host that names none', async () => {
    const dashboard = await scene('ready');
    const mute = { ...dashboard, host: { ...dashboard.host, memory_used_mib: null } } as Dashboard;
    expect(memoryPoolsOf(mute, gpuMemoryOf(mute), INSTALLED_MIB).usedMib).toBeNull();
  });

  // --- the measured disk row ---------------------------------------------------------

  it('draws the disk row from the measured mapping, where the daemon read it (AA4)', async () => {
    const dashboard = await scene('strata');
    const pools = memoryPoolsOf(dashboard, gpuMemoryOf(dashboard), INSTALLED_MIB);
    // The kernel read 46 GiB of the pack mapped and 12.4 GiB of that not in RAM. The row is that
    // figure and not the arithmetic of the file's size (85 − 29 − 48 = 8 GiB), which is what the
    // card drew before the daemon could measure anything — and for a pack whose tables the engine
    // maps, the arithmetic is the smaller of the two and says nothing about what is read on demand.
    expect(pools.streamedMib).toBe(12_698);
    expect(pools.mappedMib).toBe((46 * GIB) / MIB);
    expect(pools.measured).toBe(true);
  });

  it('falls back to the arithmetic of the file when the mapping figures are null (AA4)', async () => {
    const dashboard = await scene('strata');
    const pools = memoryPoolsOf(
      board(dashboard, { model_mapped_mib: null, model_disk_only_mib: null }),
      gpuMemoryOf(dashboard),
      INSTALLED_MIB,
    );
    // A host that cannot read the mappings (`null` on both keys) is served the older row, drawn
    // from the three figures it has: the file, the card and system memory.
    expect(pools.measured).toBe(false);
    expect(pools.streamedMib).toBe((8 * GIB) / MIB);
    expect(pools.mappedMib).toBeNull();
  });

  it('draws no disk row when the measured mapping stands whole in RAM, and never falls back (AA4)', async () => {
    const dashboard = await scene('strata');
    const pools = memoryPoolsOf(
      board(dashboard, { model_mapped_mib: (46 * GIB) / MIB, model_disk_only_mib: 0 }),
      gpuMemoryOf(dashboard),
      INSTALLED_MIB,
    );
    // Measured and zero: nothing of the model's files is left on the disk. The row is absent, and
    // the arithmetic — which would say 8 GiB — is not a second opinion, it is a guess.
    expect(pools.measured).toBe(true);
    expect(pools.streamedMib).toBeNull();
    expect(pools.mappedMib).toBe((46 * GIB) / MIB);
  });

  it('draws no disk row for Edge0, whose disk table neither source sees (native run 2026-11-14)', async () => {
    const dashboard = await scene('strata');
    // The Strata figures with an Edge0 row: the arithmetic would say 8 GiB, the mapping 12.4 GiB,
    // and Edge0 reads its ~48 GiB PLE table from the disk with direct I/O, outside both.
    const edge0 = row(dashboard, { engine_family: 'edge0', backend: 'edge0', backend_kind: 'edge0' });
    const pools = memoryPoolsOf(edge0, gpuMemoryOf(edge0), INSTALLED_MIB);
    expect(pools.streamedMib).toBeNull();
    expect(pools.measured).toBe(false);
    const arithmetic = board(edge0, { model_mapped_mib: null, model_disk_only_mib: null });
    expect(memoryPoolsOf(arithmetic, gpuMemoryOf(arithmetic), INSTALLED_MIB).streamedMib).toBeNull();
    // The other bars stand.
    expect(pools.ram?.modelMib).toBe((48 * GIB) / MIB);
    expect(pools.fileMib).toBe((85 * GIB) / MIB);
  });

  it('keeps the disk row out for a model whole on the card, whose daemon answers no mapping (AA4)', async () => {
    const dashboard = await scene('resident');
    const pools = memoryPoolsOf(dashboard, gpuMemoryOf(dashboard), INSTALLED_MIB);
    expect(pools.measured).toBe(false);
    expect(pools.mappedMib).toBeNull();
    expect(pools.streamedMib).toBeNull();
  });
});
