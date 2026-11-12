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
 * The least use a history figure is shown on: the rule the recommendation takes this PC's own use as
 * measured evidence by (`product::pairs::usage::MIN_SESSIONS` and `MIN_DECODE_TOKENS`), enough that
 * one short answer does not decide. Below it the card says the recommendation's figure instead.
 */
export const MIN_SESSIONS = 3;
export const MIN_DECODE_TOKENS = 2_000;

/** Whether the history of `row` rests on enough use to be shown as this PC's speed. */
export function enoughOf(row: ModelRow): boolean {
  const history = row.performance_history?.history ?? null;
  return history !== null && history.sessions >= MIN_SESSIONS && history.decode_tokens >= MIN_DECODE_TOKENS;
}

/**
 * Whether the daemon can measure this row at all. A backend that exposes no supported speed
 * measurements (`unavailable`) never has anything to show, which is not the same as "not measured
 * yet": the quiet line stays away from such a row instead of promising a figure.
 */
export function measurable(row: ModelRow): boolean {
  return row.performance_history?.status !== 'unavailable';
}
