// What this PC measured of a row: the averages of its model history (`performance_history`, the
// figures the Home screen's speed card draws), over every session the row's model answered in. The
// two speed orders of the sort menu and the quiet line on a card and a list row read them; the
// recommended order reads the decode figure through `recommended.ts`.
import type { ModelRow } from '../../api';

/** The averages measured on this PC for one row, each `null` where the history has none. */
export interface Measured {
  /** Tokens per second the model answered at, averaged over its sessions. */
  readonly decode: number | null;
  /** Tokens per second the model read a prompt at, averaged over its sessions. */
  readonly prompt: number | null;
  /** How many sessions the averages are over; 0 where the history does not say. */
  readonly sessions: number;
}

/**
 * The measurement of `row`, or `null` when this PC measured nothing of it: the history is absent
 * (the model never ran under the launch settings the row has now) or states neither figure. A
 * history that states one figure is a measurement of that one.
 */
export function measuredOf(row: ModelRow): Measured | null {
  const history = row.performance_history?.history ?? null;
  if (history === null) return null;
  const decode = history.decode_tps ?? null;
  const prompt = history.prompt_tps ?? null;
  if (decode === null && prompt === null) return null;
  return { decode, prompt, sessions: history.sessions };
}

/**
 * Whether the daemon can measure this row at all. A backend that exposes no supported speed
 * measurements (`unavailable`) never has anything to show, which is not the same as "not measured
 * yet": the quiet line stays away from such a row instead of promising a figure.
 */
export function measurable(row: ModelRow): boolean {
  return row.performance_history?.status !== 'unavailable';
}
