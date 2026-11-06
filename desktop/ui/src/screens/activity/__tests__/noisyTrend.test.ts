import { describe, expect, it } from 'vitest';

import { noisyHourHistory } from '../../../api/fixtureActivity';
import { rollingMedian, trendWindowMs } from '../../../components/charts/trend';
import { RANGE_1_H_MS, gridOf } from '../series';

const NOW = 1_800_000_000_000;

/** The longest stretch of the grid with no sample: its first and last slot. */
function longestIdle(decode: readonly (number | null)[]): { from: number; to: number } {
  let best = { from: 0, to: -1 };
  let from = -1;
  decode.forEach((value, slot) => {
    if (value === null && from < 0) from = slot;
    if ((value !== null || slot === decode.length - 1) && from >= 0) {
      const to = value === null ? slot : slot - 1;
      if (to - from > best.to - best.from) best = { from, to };
      from = -1;
    }
  });
  return best;
}

describe('the_trend_of_the_noisy_hour_breaks_over_idle_time', () => {
  const grid = gridOf(noisyHourHistory(NOW, null), RANGE_1_H_MS, NOW);
  const trend = rollingMedian(grid.times, grid.decode, trendWindowMs(RANGE_1_H_MS));
  const idle = longestIdle(grid.decode);

  it('the hour holds an idle stretch far longer than the 2 min trend window', () => {
    expect(trendWindowMs(RANGE_1_H_MS)).toBe(120_000);
    expect((idle.to - idle.from + 1) * grid.intervalMs).toBeGreaterThan(10 * 60_000);
  });

  it('the trend is null inside that stretch once the window has passed, and there is a line on both sides', () => {
    const windowSlots = Math.ceil(trendWindowMs(RANGE_1_H_MS) / grid.intervalMs);
    const inside = trend.slice(idle.from + windowSlots + 1, idle.to + 1);
    expect(inside.length).toBeGreaterThan(10);
    expect(inside.every((value) => value === null)).toBe(true);
    expect(trend.slice(0, idle.from).some((value) => value !== null)).toBe(true);
    expect(trend.slice(idle.to + 1).some((value) => value !== null)).toBe(true);
  });

  it('the line is broken: more than one run of values, never one run across the hour', () => {
    let runs = 0;
    let open = false;
    for (const value of trend) {
      if (value !== null && !open) runs += 1;
      open = value !== null;
    }
    expect(runs).toBeGreaterThanOrEqual(2);
  });
});
