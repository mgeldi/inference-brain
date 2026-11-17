// The numbers the sidebar's resource meter draws, worked out apart from the component so that a
// test can pin them: the card and the machine, each with the part a model holds of it and the part
// every other program holds, and on the card the part an app that borrowed it holds (the loan of a
// GPU lease, summed by the start page's own rule). The same dashboard the start page reads, the same rules it follows:
// a figure the daemon does not report stays absent and is never a zero, a difference that would go
// under zero is `null`, and the meter never estimates what it was not given.
import type { Dashboard, ProductSnapshot } from '../api';
import { gpuMemoryOf, modelRamMibOf, toGb, type GpuMemory, type Loan } from '../screens/home/homeData';

/**
 * The fill from which a pool is *tight*: 92 % of its own size held by programs that are not the
 * model. The number the mockup of the meter states (`NOTES.md`, "Knapp ab 92 % belegt"), and the one
 * the meter uses for both pools; the daemon's own verdict of a launch (`Tight` in `desktop::preview`)
 * is a judgement of one estimate against the free memory, which is a different question, and a bar
 * has no estimate to judge.
 */
export const TIGHT_FILL = 0.92;

/** One pool of memory as the meter draws it: the whole of it, the model's part, the loan, the rest. */
export interface ResourcePool {
  /** What stands in use, in GB. */
  readonly usedGb: number;
  /** The pool's own size, in GB. Always more than zero. */
  readonly totalGb: number;
  /** What the model's processes hold of it, in GB. */
  readonly modelGb: number;
  readonly modelKnown: boolean;
  /**
   * What the apps that borrowed the card hold of it (a GPU lease), in GB: the sum of the loans
   * `gpuMemoryOf` found, the start page's own figure. Zero where nothing is lent, and always zero
   * for system memory.
   */
  readonly loanGb: number;
  /** Who holds the loan, in the order the lease lists them; empty exactly when `loanGb` is zero. */
  readonly loanHolders: readonly string[];
  /** The other programs' part: the use less the model's and the loan, never below zero. */
  readonly otherGb: number;
  /**
   * Whether the use is the whole machine's. `false` where the daemon reports only the model's own
   * share: the bar draws that share alone, the numbers say whose they are, and the pool is never
   * called tight, because what is not measured cannot be near its end.
   */
  readonly wholeUse: boolean;
}

/** Everything the meter shows. A `null` pool is a pool whose numbers the daemon does not have. */
export interface Resources {
  /** The card: `null` when its memory could not be read (the meter then shows "–"). */
  readonly gpu: ResourcePool | null;
  /** The machine's memory: `null` when the daemon names no size for it. */
  readonly ram: ResourcePool | null;
  /** The card's name, as the driver reports it; `null` when there is none to name. */
  readonly gpuName: string | null;
  /** The machine's CPU threads, from the hardware inventory; `null` when the inventory has none. */
  readonly threads: number | null;
  /** The processor's name as the system states it, from the hardware inventory; `null` when it names none. */
  readonly cpuName: string | null;
}

/**
 * A processor's name as a person reads it: the system's own name without the trademark marks, the
 * clock, the core count and the "Processor" word the vendors append (`AMD Ryzen 7 9800X3D 8-Core
 * Processor` → `AMD Ryzen 7 9800X3D`, `Intel(R) Core(TM) i7-8700 CPU @ 3.20GHz` → `Intel Core
 * i7-8700`). The whole name stays in the tooltip; a name the rules would empty is kept as it is.
 */
export function cpuLabel(raw: string): string {
  const short = raw
    .replace(/\((?:R|TM)\)/gi, '')
    .replace(/\s+(?:CPU\s+)?@\s*[\d.]+\s*[GM]Hz$/i, '')
    .replace(/\s+(?:w\/|with)\s+Radeon.*$/i, '')
    .replace(/\s+\d+-Core Processor$/i, '')
    .replace(/\s+Processor$/i, '')
    .replace(/\s{2,}/g, ' ')
    .trim();
  return short === '' ? raw.trim() : short;
}

/** MiB as a GB figure of one pool: `null` for a figure that is missing or not a positive size. */
function poolOf(
  usedMib: number | null,
  totalMib: number | null,
  modelMib: number,
  wholeUse: boolean,
  loans: readonly Loan[] = [],
): ResourcePool | null {
  if (totalMib === null || totalMib <= 0) return null;
  const used = wholeUse ? (usedMib === null || usedMib < 0 ? 0 : usedMib) : modelMib;
  const model = Math.min(Math.max(0, modelMib), used);
  // The loan is drawn only where the use is the whole card's, and never past what is left of it
  // once the model has its part: the three parts add up to the use, as the start page's do.
  const lent = wholeUse ? Math.min(loans.reduce((sum, loan) => sum + Math.max(0, loan.mib), 0), used - model) : 0;
  return {
    usedGb: toGb(used),
    totalGb: toGb(totalMib),
    modelGb: toGb(model),
    modelKnown: true,
    loanGb: toGb(lent),
    loanHolders: lent > 0 ? loans.map((loan) => loan.holder) : [],
    otherGb: toGb(used - model - lent),
    wholeUse,
  };
}

/** The board's memory as the meter wants it: `null` for a card the daemon could not read. */
function gpuPool(gpu: GpuMemory | null): ResourcePool | null {
  if (gpu === null) return null;
  // The card's use is the whole card's (its driver's own figure) and the model's part of it is the
  // process the board attributes to the model. A program that borrowed the card is not the model and
  // not an "other app" either: it is the loan, the segment the start page's memory card gives it
  // (`gpuMemoryOf` sums what the lease holder's processes hold, so there is one rule for both).
  const pool = poolOf(gpu.usedMib, gpu.totalMib, gpu.modelMib, true, gpu.loans);
  return pool === null ? null : { ...pool, modelKnown: !gpu.modelUnknown };
}

/** The machine's memory: the daemon's whole-machine figures, the model's share from the board. */
function ramPool(dashboard: Pick<Dashboard, 'gpu' | 'host'>, installedMib: number | null): ResourcePool | null {
  const total = dashboard.host?.memory_total_mib ?? installedMib;
  const used = dashboard.host?.memory_used_mib ?? null;
  const model = modelRamMibOf(dashboard);
  // A host that names a total and no use: the bar shows the model's part of it, which is measured,
  // and says no more (the start page's system rail does the same, F7).
  const pool = poolOf(used, total, Math.max(0, model ?? 0), used !== null);
  const unknown = dashboard.gpu?.model_pid != null && model === null;
  return pool === null ? null : { ...pool, modelKnown: !unknown };
}

/**
 * The card's name, as the driver reports it. `null` when the board cannot be read: that is the
 * state the meter spells out in words ("GPU not readable") in place of a name. The hardware
 * inventory's name is no stand-in here — it names the card of the PC, not a board the daemon reads.
 */
function gpuNameOf(dashboard: Pick<Dashboard, 'gpu'>): string | null {
  const board = dashboard.gpu;
  if (board === null || !board.available || board.name === '') return null;
  return board.name;
}

/** The meter's numbers for one snapshot of the daemon and the product. */
export function resourcesOf(dashboard: Pick<Dashboard, 'gpu' | 'host' | 'status'>, product: ProductSnapshot | null): Resources {
  const gpu = gpuMemoryOf(dashboard);
  const installed = product?.hardware.memory_bytes ?? null;
  return {
    gpu: gpuPool(gpu),
    ram: ramPool(dashboard, installed === null || installed <= 0 ? null : Math.floor(installed / (1024 * 1024))),
    gpuName: gpuNameOf(dashboard),
    threads: product?.hardware.cpu_threads ?? null,
    cpuName: product?.hardware.cpu_name ?? null,
  };
}

/** How full a pool is, of its own size; `null` for a pool there is nothing to measure. */
export function fillOf(pool: ResourcePool | null): number | null {
  if (pool === null || pool.totalGb <= 0) return null;
  return pool.usedGb / pool.totalGb;
}

/**
 * Whether a pool is *tight*: the other programs (and a loan) hold 92 % of its own size or more, so
 * that a model no longer has the room it needs. The model's own part is never a reason: Strata fills
 * the card with its expert cache on purpose, and a card that model fills is the card working as it
 * should (the owner's rule, the same as the removed reservation caution). A pool whose use is not the
 * whole machine's is never tight, nor is one the daemon does not report, nor one whose model's part
 * the host could not attribute while a model runs (Windows: `nvidia-smi` under WDDM): what is not
 * known to be another program's is not counted as one.
 */
export function isTight(pool: ResourcePool | null): boolean {
  if (pool?.wholeUse !== true || !pool.modelKnown || pool.totalGb <= 0) return false;
  return (pool.usedGb - pool.modelGb) / pool.totalGb >= TIGHT_FILL;
}

/** What is left of a pool, in GB, never below zero; `null` for a pool with nothing to say. */
export function freeGb(pool: ResourcePool | null): number | null {
  if (pool === null) return null;
  return Math.max(0, pool.totalGb - pool.usedGb);
}

/**
 * The three widths of a pool's bar, in percent: the model's part, the loan and the other programs'
 * part of the pool's own size. Past the pool's size the parts share it out, as every rail of the app
 * does (`railWidths`): a bar never runs out of its track, and nothing is drawn past the whole.
 */
export function segmentPcts(pool: ResourcePool | null): {
  readonly modelPct: number;
  readonly loanPct: number;
  readonly otherPct: number;
} {
  if (pool === null) return { modelPct: 0, loanPct: 0, otherPct: 0 };
  const basis = Math.max(pool.totalGb, pool.usedGb, 1e-9);
  return {
    modelPct: (pool.modelGb / basis) * 100,
    loanPct: (pool.loanGb / basis) * 100,
    otherPct: (pool.otherGb / basis) * 100,
  };
}
