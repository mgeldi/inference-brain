// What the page's bar chart draws, picked from the ledger's answer: one value per bucket for the
// chosen part and unit, the bucket labels, and the words that read the chart aloud. Pure. A bucket
// nothing was measured in is `null`; a cost needs the daemon's price (a bucket has none without
// one), and the energy is the daemon's watt hours in kWh. Nothing is added up here except the pick
// of the highest bucket for the summary.
import type { EnergyBucket, EnergyHistory } from '../../api/energy';
import type { Part } from '../activity/energyCardModel';

export type Unit = 'cost' | 'energy';

/** The value of `bucket` for a part and a unit: cost as the daemon priced it, energy in kWh. */
export function valueOf(bucket: EnergyBucket | EnergyHistory['totals'], part: Part, unit: Unit): number | null {
  const wh = { total: bucket.total_wh, cpu: bucket.cpu_wh, gpu: bucket.gpu_wh }[part];
  const cost = { total: bucket.total_cost, cpu: bucket.cpu_cost, gpu: bucket.gpu_cost }[part];
  if (unit === 'cost') return cost;
  return wh === null ? null : wh / 1000;
}

/** The index of the highest value, or `null` when nothing was measured. */
export function highest(values: readonly (number | null)[]): number | null {
  let best: number | null = null;
  values.forEach((value, index) => {
    if (value === null) return;
    const current = best === null ? null : values[best];
    if (current === null || current === undefined || value > current) best = index;
  });
  return best;
}

/**
 * The values laid on the frame of the period: one slot per bucket from its start to its end, a slot
 * the daemon has no bucket for (it has not begun) or a bucket nothing was measured in is `null`.
 * `slots` is the frame; the buckets are matched to it by their start.
 */
export function frameValues(history: EnergyHistory, slots: readonly number[], part: Part, unit: Unit): readonly (number | null)[] {
  const byStart = new Map(history.buckets.map((bucket) => [bucket.start_ms, valueOf(bucket, part, unit)]));
  return slots.map((start) => byStart.get(start) ?? null);
}

/** How many slots of the frame have begun at `nowMs`: the table lists those and no more. */
export function begun(slots: readonly number[], nowMs: number): number {
  return slots.filter((start) => start < nowMs).length;
}
