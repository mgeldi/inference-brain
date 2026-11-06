// The trend over the samples of a time chart: the rolling median of the samples that lie in a window
// ending at each point, so that a chart of noisy 5 s samples reads as a line. The window follows the
// visible span (30 s up to 10 min visible, 2 min up to 2 h, 15 min beyond), and the trend breaks
// where the samples stopped for longer than the window: the line never bridges idle time. Pure, so
// that a test can run it over windows, gaps and empty series. Start at `rollingMedian`.

const SECOND_MS = 1000;
const MINUTE_MS = 60 * SECOND_MS;

/** The trend window that fits a visible span: 30 s, 2 min or 15 min. */
export function trendWindowMs(spanMs: number): number {
  if (spanMs <= 10 * MINUTE_MS) return 30 * SECOND_MS;
  if (spanMs <= 2 * 60 * MINUTE_MS) return 2 * MINUTE_MS;
  return 15 * MINUTE_MS;
}

/** The median of the numbers, the middle one for an odd count, the mean of the two in the middle for an even one. */
function median(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const half = Math.floor(sorted.length / 2);
  if (sorted.length % 2 === 1) return sorted[half] ?? 0;
  return ((sorted[half - 1] ?? 0) + (sorted[half] ?? 0)) / 2;
}

/**
 * The rolling median of `values` sampled at `times` (oldest first, `null` is no sample): at each
 * point, the median of the samples that lie in `[time − windowMs, time]`. A point whose window
 * holds no sample at all — the samples stopped for longer than the window, the idle time of a lease
 * — is `null`, so the trend line breaks there and never bridges the silence.
 */
export function rollingMedian(times: readonly number[], values: readonly (number | null)[], windowMs: number): (number | null)[] {
  const trend: (number | null)[] = new Array<number | null>(times.length).fill(null);
  let start = 0; // the oldest sample that is inside the window of the current point
  for (let index = 0; index < times.length; index += 1) {
    const time = times[index] ?? 0;
    while (start < index && (times[start] ?? 0) < time - windowMs) start += 1;
    const window: number[] = [];
    for (let slot = start; slot <= index; slot += 1) {
      const value = values[slot];
      if (value !== null && value !== undefined && Number.isFinite(value)) window.push(value);
    }
    if (window.length > 0) trend[index] = median(window);
  }
  return trend;
}
