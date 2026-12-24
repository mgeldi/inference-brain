import { describe, expect, it } from 'vitest';

import { EDGE_LAG_MS, easeOut, holdAtEdge, mix, startOf, stepMs, windowAt, type Row } from './glide';

describe('the window of a live chart', () => {
  it('ends a little behind the clock, so that a finished answer comes in at the edge', () => {
    expect(windowAt(100_000, 60_000)).toEqual({ fromMs: 40_000 - EDGE_LAG_MS, toMs: 100_000 - EDGE_LAG_MS });
  });

  it('waits until it has moved by a visible step: often for minutes, seldom for a day', () => {
    expect(stepMs(300_000, 1000)).toBeCloseTo(100, 6);
    expect(stepMs(86_400_000, 1000)).toBe(1000);
  });
});

describe('the way from the drawn line to a new reading', () => {
  it('starts each value on the old line at the same moment', () => {
    expect(startOf('line', [0, 10], [100, 200], [0, 5, 10], [1, 1, 1])).toEqual([100, 150, 200]);
  });

  it('goes on from the last value, and starts anew after a pause', () => {
    expect(startOf('line', [0, 10], [100, 200], [10, 15], [200, 260])).toEqual([200, 200]);
    expect(startOf('line', [0, 10], [100, 200], [200], [260])).toEqual([260]);
  });

  it('lets a new bar grow from the ground, a dot stand where it is and a gap be a gap', () => {
    expect(startOf('bars', [0, 10], [5, 6], [0, 10, 20], [5, 8, 7])).toEqual([5, 6, 0]);
    expect(startOf('points', [0], [5], [0, 10], [5, 9])).toEqual([5, 9]);
    expect(startOf('line', [0, 10], [5, 6], [0, 10], [null, 6])).toEqual([null, 6]);
  });

  it('ends exactly on the new values', () => {
    const out: Row = [];
    mix([0, null, 4], [10, 7, null], 0.5, out);
    expect(out).toEqual([5, 7, null]);
    mix([0, null, 4], [10, 7, null], easeOut(1), out);
    expect(out).toEqual([10, 7, null]);
  });
});

describe('the readings beyond the right edge', () => {
  it('wait on the edge with the running answer, and take their own place when the edge passes', () => {
    const own = [10, 20, 21];
    const xs = [10, 20, 21, 0];
    holdAtEdge(xs, own, 19);
    expect(xs).toEqual([10, 19, 19, 19]);
    holdAtEdge(xs, own, 20.5);
    expect(xs).toEqual([10, 20, 20.5, 20.5]);
    expect(holdAtEdge(xs, own, 25)).toBe(true);
    expect(xs).toEqual([10, 20, 21, 25]);
    expect(holdAtEdge([10, 20, 21], own, 25)).toBe(false);
  });
});
