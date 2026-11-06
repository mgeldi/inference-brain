// The geometry of the line chart, apart from the component so that a test can pin it: the axis,
// the scale, the clamping, the gaps and the end dot. Every number a chart draws comes from here.

export interface Plot {
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
}

export interface Point {
  readonly x: number;
  readonly y: number;
}

/** A clean axis: tick values from 0 to `max`, evenly spaced. */
export interface Axis {
  readonly max: number;
  readonly ticks: readonly number[];
}

const FACTORS = [1, 2, 2.5, 5, 10] as const;

/**
 * Round tick values for data that goes up to `dataMax`: 0 / 50 / 100 / 150 for 131, 0 / 50 / … / 250
 * for 227.5, 0 / 0.2 / … / 1 for 0.8. The axis ceiling is the smallest multiple of a step of
 * {1, 2, 2.5, 5} times a power of ten that lies **above** the data max and needs at most `intervals`
 * intervals (of those, the smallest step wins, so 227.5 goes to 250 in 50s and not in 250s).
 */
export function niceAxis(dataMax: number, intervals = 5): Axis {
  if (!Number.isFinite(dataMax) || dataMax <= 0) return { max: 1, ticks: [0, 1] };
  // Canvas arithmetic leaves float dust (5 × 0.2 = 1.0000000000000002); a tick reads clean.
  const clean = (value: number): number => Number(value.toPrecision(12));
  const raw = dataMax / intervals;
  const power = 10 ** Math.floor(Math.log10(raw));
  let best = Number.POSITIVE_INFINITY;
  let bestStep = Number.POSITIVE_INFINITY;
  let bestCount = 0;
  for (const scale of [power, power * 10]) {
    for (const factor of FACTORS) {
      const step = factor * scale;
      if (step <= raw) continue; // would need more than `intervals` intervals
      const count = Math.floor(dataMax / step) + 1;
      const max = clean(count * step);
      if (max < best || (max === best && step < bestStep)) {
        best = max;
        bestStep = step;
        bestCount = count;
      }
    }
  }
  return { max: best, ticks: Array.from({ length: bestCount + 1 }, (_, index) => clean(index * bestStep)) };
}

/** How many decimals the ticks of an axis need to read exactly: 0 for 0 / 50 / 100, 1 for 0 / 2.5 / 5, 2 beyond. */
export function tickDecimals(ticks: readonly number[]): number {
  for (const decimals of [0, 1, 2]) {
    const factor = 10 ** decimals;
    if (ticks.every((tick) => Math.abs(tick * factor - Math.round(tick * factor)) < 1e-9)) return decimals;
  }
  return 3;
}

/** The y position of `value`; a value outside the axis is clamped to its ends, never drawn outside the plot. */
export function scaleY(value: number, axisMax: number, plot: Plot): number {
  const share = axisMax <= 0 ? 0 : Math.min(1, Math.max(0, value / axisMax));
  return plot.bottom - share * (plot.bottom - plot.top);
}

/** The x position of sample `index` of `count` samples spread over the plot's width. */
export function scaleX(index: number, count: number, plot: Plot): number {
  if (count <= 1) return plot.right;
  return plot.left + (index / (count - 1)) * (plot.right - plot.left);
}

/** The sample nearest to an x position (for the crosshair), clamped to the data. */
export function nearestIndex(x: number, count: number, plot: Plot): number {
  if (count <= 1) return 0;
  const share = (x - plot.left) / (plot.right - plot.left);
  return Math.min(count - 1, Math.max(0, Math.round(share * (count - 1))));
}

/** A hairline that lands on whole device pixels: `round(y * dpr) / dpr + 0.5 / dpr`. */
export function crisp(y: number, dpr: number): number {
  return Math.round(y * dpr) / dpr + 0.5 / dpr;
}

const fixed = (value: number): string => value.toFixed(1);

/** A run of samples without a gap. */
export interface Run {
  readonly points: readonly Point[];
}

/** The points of `values`, split into runs wherever a sample is missing (`null`). */
export function runs(values: readonly (number | null)[], axisMax: number, plot: Plot): readonly Run[] {
  const result: Point[][] = [];
  let current: Point[] = [];
  values.forEach((value, index) => {
    if (value === null || !Number.isFinite(value)) {
      if (current.length > 0) result.push(current);
      current = [];
      return;
    }
    current.push({ x: scaleX(index, values.length, plot), y: scaleY(value, axisMax, plot) });
  });
  if (current.length > 0) result.push(current);
  return result.map((points) => ({ points }));
}

/** The `d` of the line: one `M ... L ...` per run, so a gap is a break, not a bridge. */
export function linePath(chartRuns: readonly Run[]): string {
  return chartRuns
    .map((run) => run.points.map((point, index) => `${index === 0 ? 'M' : 'L'}${fixed(point.x)} ${fixed(point.y)}`).join(''))
    .join('');
}

/** The `d` of the wash under the line: each run closed down to the baseline. */
export function areaPath(chartRuns: readonly Run[], baseline: number): string {
  return chartRuns
    .filter((run) => run.points.length > 1)
    .map((run) => {
      const first = run.points[0];
      const last = run.points[run.points.length - 1];
      if (first === undefined || last === undefined) return '';
      const line = run.points.map((point, index) => `${index === 0 ? 'M' : 'L'}${fixed(point.x)} ${fixed(point.y)}`).join('');
      return `${line}L${fixed(last.x)} ${fixed(baseline)}L${fixed(first.x)} ${fixed(baseline)}Z`;
    })
    .join('');
}

/** The end dot: the last sample that has a value, or `null` when there is none. */
export function endPoint(chartRuns: readonly Run[]): Point | null {
  const last = chartRuns[chartRuns.length - 1];
  return last?.points[last.points.length - 1] ?? null;
}

/** The largest finite value of all series; 0 when there is none. */
export function maxOf(series: readonly (readonly (number | null)[])[]): number {
  let max = 0;
  for (const values of series) {
    for (const value of values) {
      if (value !== null && Number.isFinite(value) && value > max) max = value;
    }
  }
  return max;
}

// --- bars ---------------------------------------------------------------------------------------

/** One bar of a bar chart. */
export interface Bar {
  /** The index of the value it stands for. */
  readonly index: number;
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** The widest a bar gets, so that a chart of a few buckets does not draw slabs. */
export const MAX_BAR_WIDTH = 28;

/** The width of the band each of `count` values has in the plot. */
export function bandWidth(count: number, plot: Plot): number {
  return count <= 0 ? 0 : (plot.right - plot.left) / count;
}

/**
 * The bars of `values` in `plot`: one band per value, the bar centred in it at 70 % of the band (and
 * at most `MAX_BAR_WIDTH`, at least 1 px). A value that is `null` was not measured and has no bar; 0
 * was measured and is a 1 px mark on the baseline, so the two never look alike. A value above the
 * axis is clamped to its top.
 */
export function bars(values: readonly (number | null)[], axisMax: number, plot: Plot): readonly Bar[] {
  const band = bandWidth(values.length, plot);
  const width = Math.min(MAX_BAR_WIDTH, Math.max(1, band * 0.7));
  const result: Bar[] = [];
  values.forEach((value, index) => {
    if (value === null || !Number.isFinite(value)) return;
    const top = scaleY(value, axisMax, plot);
    const height = Math.max(1, plot.bottom - top);
    result.push({ index, x: plot.left + index * band + (band - width) / 2, y: plot.bottom - height, width, height });
  });
  return result;
}

/** The band an x position falls in (for the hover), clamped to the data. */
export function bandIndex(x: number, count: number, plot: Plot): number {
  if (count <= 1) return 0;
  return Math.min(count - 1, Math.max(0, Math.floor((x - plot.left) / bandWidth(count, plot))));
}
