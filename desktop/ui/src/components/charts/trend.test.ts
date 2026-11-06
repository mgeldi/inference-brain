import { describe, expect, it } from 'vitest';

import { rollingMedian, trendWindowMs } from './trend';

const timesOf = (count: number, intervalMs: number) => Array.from({ length: count }, (_, index) => index * intervalMs);

describe('trend_window_follows_the_visible_span', () => {
  it('takes 30 s up to ten minutes, 2 min up to two hours, 15 min beyond', () => {
    expect(trendWindowMs(60 * 1000)).toBe(30_000);
    expect(trendWindowMs(10 * 60_000)).toBe(30_000);
    expect(trendWindowMs(10 * 60_000 + 1)).toBe(120_000);
    expect(trendWindowMs(2 * 60 * 60_000)).toBe(120_000);
    expect(trendWindowMs(2 * 60 * 60_000 + 1)).toBe(900_000);
    expect(trendWindowMs(24 * 60 * 60_000)).toBe(900_000);
  });
});

describe('rolling_median_of_the_window_ending_at_each_point', () => {
  it('is the value itself for a steady series', () => {
    const times = timesOf(12, 5000);
    const values = times.map(() => 120);
    expect(rollingMedian(times, values, 30_000)).toEqual(times.map(() => 120));
  });

  it('takes the median of the samples in the window: 30 s of 5 s samples looks back six points', () => {
    const times = timesOf(12, 5000);
    const values = [10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
    const trend = rollingMedian(times, values, 30_000);
    // The window of the sample at 35 s holds the seven samples from 5 s to 35 s (a window of exactly
    // 30 s counts); their median is the middle one.
    expect(trend[7]).toBe(50);
    // The middle of two for a window of two.
    expect(trend[1]).toBe(15);
  });

  it('the empty series has no trend, and a single point trends as itself', () => {
    expect(rollingMedian([], [], 30_000)).toEqual([]);
    expect(rollingMedian([1000], [42], 30_000)).toEqual([42]);
    expect(rollingMedian([1000], [null], 30_000)).toEqual([null]);
  });

  it('a gap shorter than the window carries the trend across, so the line keeps going', () => {
    const times = timesOf(12, 5000);
    const values: (number | null)[] = [100, 100, 100, null, null, 100, 100, 100, 100, 100, 100, 100];
    const trend = rollingMedian(times, values, 30_000);
    expect(trend[3]).toBe(100);
    expect(trend[4]).toBe(100);
    expect(trend.every((value) => value === 100)).toBe(true);
  });

  it('breaks where there were no samples for longer than the window: no line across idle time', () => {
    const times = timesOf(24, 5000);
    // Six samples (25 s), a minute of idle, then samples again; the window is 30 s.
    const values: (number | null)[] = [
      100, 100, 100, 100, 100, 100, null, null, null, null, null, null, null, null, null, null, null, null, 80, 80, 80, 80, 80, 80,
    ];
    const trend = rollingMedian(times, values, 30_000);
    // The 5 s gaps inside the window carry the trend: the line runs to the 55 s point.
    expect(trend[6]).toBe(100);
    expect(trend[11]).toBe(100);
    // From 60 s on the newest sample is older than the window: the line is broken.
    expect(trend.slice(12, 18)).toEqual([null, null, null, null, null, null]);
    // It resumes at the first sample after the idle stretch.
    expect(trend[18]).toBe(80);
    expect(trend[23]).toBe(80);
  });

  it('opens with nulls until the first sample', () => {
    const times = timesOf(12, 5000);
    const values: (number | null)[] = [null, null, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50];
    const trend = rollingMedian(times, values, 30_000);
    expect(trend.slice(0, 2)).toEqual([null, null]);
    expect(trend[2]).toBe(50);
  });
});
