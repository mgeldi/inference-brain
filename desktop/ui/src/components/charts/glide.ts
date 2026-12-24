// The arithmetic of a chart that moves with the clock: where its window stands now, how a new
// reading flows out of the line that was drawn, and how long the next step may wait. New data never
// lands in one jump: the drawn values go over to it, and between two readings the window itself moves
// on. Pure, so that a test can pin it; `liveDraw.ts` drives a chart with it.

/** How long the drawn line takes to go over to new values. */
export const BLEND_MS = 500;

/**
 * How far behind the clock the right edge stands: the time a finished answer needs to reach the page
 * (the shell asks every second), so a new dot comes in at the edge and does not appear beside it.
 */
export const EDGE_LAG_MS = 2000;

/** The pause a line may flow over when it goes on after its last value; a longer one is a gap. */
export const JOIN_MS = 60_000;

/** The least move of the window that is worth a drawing, in device pixels. */
const STEP_PX = 1 / 3;

export type RowKind = 'points' | 'line' | 'bars';
export type Row = (number | null)[];

/** The window a chart of the last `spanMs` shows at `nowMs`. */
export function windowAt(nowMs: number, spanMs: number): { readonly fromMs: number; readonly toMs: number } {
  const toMs = nowMs - EDGE_LAG_MS;
  return { fromMs: toMs - spanMs, toMs };
}

/** How long the window may stand still before it has moved by a visible step. */
export function stepMs(spanMs: number, devicePx: number): number {
  return Math.min(1000, Math.max(16, (spanMs / Math.max(1, devicePx)) * STEP_PX));
}

/** Fast at first, then slowing into its end: 0 at 0, 1 from 1 on. */
export function easeOut(progress: number): number {
  const rest = 1 - Math.min(1, Math.max(0, progress));
  return 1 - rest * rest * rest;
}

/** What the old line showed at the moment `x` (seconds), searched from `hint` on. */
function valueAt(xs: ArrayLike<number>, ys: Row, x: number, hint: number): { readonly value: number | null; readonly at: number } {
  let at = hint;
  while (at + 1 < xs.length && (xs[at + 1] ?? 0) <= x) at += 1;
  const left = ys[at] ?? null;
  const leftX = xs[at] ?? 0;
  if (at + 1 >= xs.length) return { value: x - leftX > JOIN_MS / 1000 ? null : left, at };
  if (x < leftX) return { value: null, at };
  const right = ys[at + 1] ?? null;
  const rightX = xs[at + 1] ?? leftX;
  if (left === null || right === null || rightX <= leftX) return { value: left ?? right, at };
  return { value: left + (right - left) * ((x - leftX) / (rightX - leftX)), at };
}

/**
 * Where each value of a new row starts from: the old line at the same moment, its last value for a
 * line that goes on, the ground for a bar that is new. A dot is one answer's own figure and starts
 * where it stands.
 */
export function startOf(kind: RowKind, oldXs: ArrayLike<number>, oldYs: Row, newXs: ArrayLike<number>, newYs: Row): Row {
  if (kind === 'points' || oldXs.length === 0) return newYs.slice();
  const lastOld = oldXs[oldXs.length - 1] ?? 0;
  let hint = 0;
  return newYs.map((value, index) => {
    if (value === null) return null;
    const x = newXs[index] ?? 0;
    if (kind === 'bars' && x > lastOld) return 0;
    const old = valueAt(oldXs, oldYs, x, hint);
    hint = old.at;
    return old.value ?? value;
  });
}

/**
 * Keeps what lies beyond the right edge on it, and gives a moment the edge has passed its own place
 * back. The edge runs behind the clock, so a reading of the last two seconds lies beyond it: held,
 * the line ends in the picture. A moment without its own place (the running answer, the last of
 * `xs`) stands on the edge. Says whether anything moved.
 */
export function holdAtEdge(xs: number[], own: readonly number[], edge: number): boolean {
  let moved = false;
  for (let index = xs.length - 1; index >= 0; index -= 1) {
    const at = Math.min(own[index] ?? edge, edge);
    if (at === own[index] && xs[index] === at) break;
    moved ||= xs[index] !== at;
    xs[index] = at;
  }
  return moved;
}

/** Writes the row between `from` and `to` at `progress` into `out`. A gap is a gap at once. */
export function mix(from: Row, to: Row, progress: number, out: Row): void {
  for (let index = 0; index < to.length; index += 1) {
    const end = to[index] ?? null;
    const start = from[index] ?? null;
    out[index] = end === null || start === null ? end : start + (end - start) * progress;
  }
}
