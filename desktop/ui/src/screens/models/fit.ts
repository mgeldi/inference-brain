// The fit of one catalog row on this machine, as the daemon judged it. The window judges nothing:
// each served row carries a `fit` (the verdict, and the parts of the launch's estimate where the
// launch places them), judged by the daemon with the rules of its memory preflight against the card
// it published beside the list (`fit_machine`). This file only turns that into what the page
// draws: the kind that picks the words, and the parts of the bar. A figure it computes is a
// presentation of served ones (the parts added up, how far past the card they run), never a
// verdict.
//
// A row with no `fit` (a daemon from before the verdict, or the daemon's own cached list) is
// `unknown`: the daemon did not say, and the window does not guess from the estimate and the card.
// A row the daemon could not judge (its verdict is `unknown`) is the same, with no bar: the parts
// it carries belong to a launch whose fit nobody knows.
import type { Fit as ServedFit, FitSplit, ModelRow as CatalogRow } from '../../api';
import { MIB_PER_GIB } from '../../lib/size';

/** MiB in a GiB; the bars are drawn in GB on a 0 to 128 scale, counted the way the sizes are. */
const BYTES_PER_MIB = 1024 ** 2;

/** What the machine reports about itself, or `null` where it says nothing. */
export interface Machine {
  /** The whole card: where the bars' tick sits. */
  readonly gpuMib: number | null;
  /** What a launch will have on it, as the daemon counted it for the verdicts; `null` when it said none. */
  readonly budgetMib: number | null;
  /** The system memory, from the hardware probe: the daemon publishes none. */
  readonly ramBytes: number | null;
}

export type FitKind =
  /** Fits the card: a bar on the GPU. */
  | 'gpu'
  /** The launch keeps part of the weights in system memory, and the card and the memory hold them. */
  | 'system'
  /** More than the card (or the card and the memory) can hold. */
  | 'too-big'
  /** The engine the row names is not installed. */
  | 'engine-missing'
  /** The weights are not on this PC and no download is running. */
  | 'not-here'
  /** The file is there and is no whole model: empty, another kind of file, or cut off. */
  | 'damaged'
  /** The model runs on another machine: nothing is stored here. */
  | 'remote'
  /** The daemon does not say: it has nothing to judge, or it served no verdict at all. */
  | 'unknown';

export interface Fit {
  readonly kind: FitKind;
  /** The bar, in GB: what the GPU holds and what system memory holds. Zero for both draws a bare track. */
  readonly gpuGb: number;
  readonly ramGb: number;
  /** The part past the card is drawn in the "does not fit" colour. */
  readonly doesNotFit: boolean;
  /** How far past what the machine holds, in GB, for a model that does not fit; `null` when no figure says. */
  readonly overGb: number | null;
  /** The size on disk, in bytes, when the daemon knows it. */
  readonly sizeBytes: number | null;
  /** For `damaged`: the product service's code of what keeps the row from starting (`file_fault`). */
  readonly fault?: string;
  /** For `damaged`: the rest of it (`fault_detail`: Strata's reason, the missing member), as served. */
  readonly faultDetail?: unknown;
  /** Whether the bar says where the parts sit (false: the daemon served no split). */
  readonly placed: boolean;
  /** The placed launch charges more Windows commit than is free: it may start, with almost no reservation left. */
  readonly commitTight?: { readonly needsMib: number; readonly freeMib: number };
  /** The placed row states less screen reserve than the setup writes for this card; the verdict stays. */
  readonly reserveShort?: { readonly statedMib: number; readonly floorMib: number };
}

const BARE: Omit<Fit, 'kind'> = { gpuGb: 0, ramGb: 0, doesNotFit: false, overGb: null, sizeBytes: null, placed: false };

/** The kind a served verdict is drawn as; a word this build does not know is `unknown`, as the schema reads it. */
const KIND_OF_VERDICT: Readonly<Record<ServedFit['verdict'], FitKind>> = {
  gpu: 'gpu',
  system_memory: 'system',
  does_not_fit: 'too-big',
  unknown: 'unknown',
};

/** What the launch stands on the card (the weights it keeps there, its cache and the engine's allowance) and what system memory holds, in MiB. */
export function partsOf(split: FitSplit): { readonly onCard: number; readonly inMemory: number; readonly weights: number } {
  const gpuWeights = split.weights_gpu_mib ?? 0;
  const inMemory = split.weights_ram_mib ?? 0;
  return {
    onCard: gpuWeights + (split.kv_mib ?? 0) + (split.projector_mib ?? 0) + (split.overhead_mib ?? 0),
    inMemory,
    weights: gpuWeights + inMemory,
  };
}

/**
 * How far past the machine a launch that does not fit runs, in MiB: what the card must hold past
 * what it will have, or the weights past the card and the memory together, whichever is larger.
 * `null` when no figure says (the daemon judged it without the figures this needs).
 */
function overMib(parts: ReturnType<typeof partsOf>, machine: Machine): number | null {
  const capacity = machine.budgetMib ?? machine.gpuMib;
  const pastCard = capacity === null ? 0 : parts.onCard - capacity;
  const pastMachine =
    machine.gpuMib === null || machine.ramBytes === null ? 0 : parts.weights - (machine.gpuMib + machine.ramBytes / BYTES_PER_MIB);
  const over = Math.max(pastCard, pastMachine);
  return over > 0 ? over : null;
}

/** The bar of a row the daemon judged and placed. */
function placed(kind: FitKind, split: FitSplit, machine: Machine, sizeBytes: number | null): Fit {
  const parts = partsOf(split);
  if (kind !== 'too-big') {
    return { ...BARE, kind, sizeBytes, gpuGb: parts.onCard / MIB_PER_GIB, ramGb: parts.inMemory / MIB_PER_GIB, placed: true };
  }
  // The card is drawn full to what it will have; what runs past it joins what system memory holds,
  // in the colour of what does not fit.
  const capacity = machine.budgetMib ?? machine.gpuMib;
  const onCard = capacity === null ? parts.onCard : Math.min(parts.onCard, capacity);
  const over = overMib(parts, machine);
  return {
    ...BARE,
    kind,
    sizeBytes,
    gpuGb: onCard / MIB_PER_GIB,
    ramGb: (parts.onCard - onCard + parts.inMemory) / MIB_PER_GIB,
    doesNotFit: true,
    overGb: over === null ? null : over / MIB_PER_GIB,
    placed: true,
  };
}

/** The daemon's verdict on `row`, drawn: nothing is judged here. */
function served(row: CatalogRow, machine: Machine): Fit {
  const sizeBytes = row.artifact_bytes;
  const fit = row.fit;
  if (fit === null) return { ...BARE, kind: 'unknown', sizeBytes };
  const kind = KIND_OF_VERDICT[fit.verdict];
  if (kind === 'unknown') return { ...BARE, kind, sizeBytes };
  if (fit.split === null) return { ...BARE, kind, sizeBytes };
  const drawn = placed(kind, fit.split, machine, sizeBytes);
  const tight = fit.commit_tight;
  const short = fit.reserve_short;
  return {
    ...drawn,
    ...(tight ? { commitTight: { needsMib: tight.needs_mib, freeMib: tight.free_mib } } : {}),
    ...(short ? { reserveShort: { statedMib: short.stated_mib, floorMib: short.floor_mib } } : {}),
  };
}

/**
 * The fit of `row`. `downloading` is a running download of this row's weights: the row is then not
 * "not on this PC", and the daemon's own word stands (it judges the file that is on disk, so a
 * download in flight is `unknown` until the file is there). A model that is too big says so first:
 * no engine to install changes that.
 */
export function fitOf(row: CatalogRow, machine: Machine, downloading: boolean, fileFault: string | null = null, faultDetail: unknown = null): Fit {
  if (row.availability === 'remote') return { ...BARE, kind: 'remote' };
  // The product service read the file and found no whole model in it: no verdict on its size is
  // worth drawing, and the card is not one a start may stop the working model for.
  if (fileFault !== null && !downloading && row.availability !== 'missing') return { ...BARE, kind: 'damaged', sizeBytes: row.artifact_bytes, fault: fileFault, faultDetail };
  if (row.availability === 'missing' && !downloading) return { ...BARE, kind: 'not-here' };
  const fit = served(row, machine);
  if (row.availability === 'backend-missing' && fit.kind !== 'too-big') return { ...fit, kind: 'engine-missing' };
  return fit;
}
