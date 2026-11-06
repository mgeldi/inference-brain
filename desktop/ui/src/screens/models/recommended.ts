// The "Recommended" order of the Models screen (the menu's "Recommended" / "Empfohlen"): the models
// this PC runs well, the most capable first. It judges nothing about a model's quality: the figures
// below answer, and they are the ones the page already draws.
//
// **Where it runs** is the verdict the daemon served for the row and the cards show — `gpu`, or
// `system_memory` when the launch keeps part of the weights in system memory and the memory holds
// them (`fit.ts` draws exactly these two). A `does_not_fit`, a verdict the daemon never gave, a file
// that is not here, an engine that is not installed and a model that runs on another machine are not
// "runs well here", at any speed.
//
// **How fast it answers** is the decode of the row's own model history (`performance_history`, the
// figure the Home screen's speed card draws) when it has one; without a measurement, the tier the
// catalog names for the row (`speed_tier`, the routing metadata a card of the setup list is judged
// by). A tier is a word, not a figure, so it stands at the **floor** of its band: `very-fast` at the
// 30 tokens per second the pair list calls fast, `fast` at the 15 this order asks for, `medium` and
// `slow` below the bar. The band's floor orders the rows among themselves; it is never shown to a
// person, who reads the verdict and, where the daemon measured, the measured speed.
//
// **How capable it is** is the model's TOTAL parameters, not the parameters a token reads: a mixture
// of experts that reads 6 billion of its 177 per token is a model of 177 billion, and ranks above a
// dense 27 billion. The daemon reads the total from the GGUF header of the row's file
// (`total_parameters_b`); a row whose file is no GGUF (a safetensors directory, a remote model) or
// states no size falls back to the catalog's `active_parameters_b`, which for a dense model is its
// total, and a row with neither is the smallest of all, never a middle of the pack.
//
// **The order** of the rows that run well is: total parameters, largest first; then the model
// **file** — the rows that share one file (the same weights under 262K, 500K and 1M of context)
// stay together, ordered between files by the faster of their rows, then by the catalog; inside a
// file the larger context first, then the faster measured decode. The rows that do not run well
// follow in the order `fit` gives (`orders.ts`).
import type { ModelRow } from '../../api';
import type { FitKind } from './fit';
import type { ModelItem } from './items';
import { measuredOf } from './measured';

/** The slowest decode a model may have and still run well here, tokens per second. */
export const SMOOTH_TPS = 15;

/** What each word of `speed_tier` stands at for the order, tokens per second: the floor of its band, never a figure a person reads. */
const TIER_TPS: Readonly<Record<string, number>> = {
  'very-fast': 30,
  fast: SMOOTH_TPS,
  medium: 8,
  slow: 3,
  unknown: 0,
};

/** What a row answers for its speed: the decode measured of this row, or the tier the catalog names. */
export type Speed = { readonly source: 'measured'; readonly tps: number } | { readonly source: 'estimated'; readonly tps: number };

/**
 * The decode speed of `row`: its measured history when it has one — the average over every session
 * this PC had of this row — and the floor of its catalog tier's band for a row nobody has measured.
 * A row with no measurement and no tier (the daemon's own cached list) stands at zero.
 */
export function speedOf(row: ModelRow): Speed {
  const decode = measuredOf(row)?.decode ?? null;
  if (decode !== null) return { source: 'measured', tps: decode };
  return { source: 'estimated', tps: TIER_TPS[row.speed_tier] ?? 0 };
}

/**
 * The parameters of `row`, in billions: the rough measure of what a model can do. It is the TOTAL
 * the daemon read of the GGUF header (`total_parameters_b`); without one, the catalog's
 * `active_parameters_b` (for a dense model all of its parameters, for a mixture of experts only the
 * share a token reads, which understates it); without either, 0.
 */
export function parametersOf(row: ModelRow): number {
  return row.total_parameters_b ?? row.active_parameters_b ?? 0;
}

/** The two verdicts of the cards that mean "this PC runs it": on the GPU, and on the GPU and system memory. */
const RUNS_HERE: readonly FitKind[] = ['gpu', 'system'];

/** Whether `item` runs well on this PC: the card's verdict is one of the two, and the decode reaches the bar. */
export function runsWell(item: ModelItem): boolean {
  return RUNS_HERE.includes(item.fit.kind) && speedOf(item.row).tps >= SMOOTH_TPS;
}

/** What the order reads of a row: whether it runs well, how capable it is, which file it is, how much it remembers and how fast it answers. */
export interface Recommended {
  readonly runs: boolean;
  readonly parameters: number;
  /** The row's model file: rows with the same one are variants of one model. A row with no file stands alone. */
  readonly file: string;
  readonly context: number;
  readonly tps: number;
}

/** The figures `item` is ranked by. */
export function recommendedKeyOf(item: ModelItem): Recommended {
  const file = item.row.file.trim();
  return {
    runs: runsWell(item),
    parameters: parametersOf(item.row),
    // A row that names no file is not a variant of any other: its key is its own.
    file: file === '' ? `\u0000${item.key}` : file,
    context: item.row.context,
    tps: speedOf(item.row).tps,
  };
}
