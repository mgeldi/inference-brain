import { describe, expect, it } from 'vitest';

import { areaPath, crisp, endPoint, linePath, maxOf, nearestIndex, niceAxis, runs, scaleX, scaleY, type Plot } from './path';

const plot: Plot = { left: 0, right: 100, top: 10, bottom: 110 };

describe('line_chart_path_generator_units', () => {
  it('picks round ticks: 0 / 50 / 100 / 150 for data up to 131', () => {
    expect(niceAxis(131)).toEqual({ max: 150, ticks: [0, 50, 100, 150] });
    expect(niceAxis(100).ticks).toEqual([0, 25, 50, 75, 100, 125]);
    expect(niceAxis(0)).toEqual({ max: 1, ticks: [0, 1] });
    expect(niceAxis(Number.NaN).ticks).toEqual([0, 1]);
    expect(niceAxis(7.4).ticks.at(-1)).toBe(niceAxis(7.4).max);
  });

  it('fits the axis to the data: the smallest multiple above it with at most 5 intervals', () => {
    // The owner's chart: 227.5 peaks at 250 in 50s, not at 300 with a third of the frame empty.
    expect(niceAxis(227.5)).toEqual({ max: 250, ticks: [0, 50, 100, 150, 200, 250] });
    expect(niceAxis(0.8)).toEqual({ max: 1, ticks: [0, 0.2, 0.4, 0.6, 0.8, 1] });
    // The step is one of 1, 2, 2.5, 5 times a power of ten, and never needs more than 5 intervals.
    for (const dataMax of [1, 7.4, 131, 227.5, 0.8, 0.2, 3, 999, 1000, 46, 251, 0.004]) {
      const axis = niceAxis(dataMax);
      expect(axis.ticks.length - 1).toBeLessThanOrEqual(5);
      expect(axis.max).toBeGreaterThan(dataMax);
      expect(axis.ticks.at(-1)).toBe(axis.max);
    }
  });

  it('maps values to y and clamps what is outside the axis', () => {
    expect(scaleY(0, 100, plot)).toBe(110);
    expect(scaleY(100, 100, plot)).toBe(10);
    expect(scaleY(50, 100, plot)).toBe(60);
    expect(scaleY(500, 100, plot)).toBe(10);
    expect(scaleY(-3, 100, plot)).toBe(110);
    expect(scaleY(5, 0, plot)).toBe(110);
  });

  it('spreads samples over the plot width and finds the nearest one', () => {
    expect(scaleX(0, 5, plot)).toBe(0);
    expect(scaleX(4, 5, plot)).toBe(100);
    expect(scaleX(0, 1, plot)).toBe(100);
    expect(nearestIndex(49, 5, plot)).toBe(2);
    expect(nearestIndex(-20, 5, plot)).toBe(0);
    expect(nearestIndex(900, 5, plot)).toBe(4);
  });

  it('breaks the line at a gap instead of bridging it', () => {
    const chartRuns = runs([10, 20, null, 40, 50], 100, plot);
    expect(chartRuns).toHaveLength(2);
    expect(linePath(chartRuns).match(/M/g)).toHaveLength(2);
    expect(runs([null, null], 100, plot)).toEqual([]);
    expect(runs([Number.NaN, 5], 100, plot)).toHaveLength(1);
  });

  it('puts the end dot on the last sample that has a value', () => {
    const chartRuns = runs([10, 20, 30, null], 100, plot);
    expect(endPoint(chartRuns)).toEqual({ x: scaleX(2, 4, plot), y: scaleY(30, 100, plot) });
    expect(endPoint([])).toBeNull();
  });

  it('closes the wash of each run down to the baseline, and skips a lone sample', () => {
    const area = areaPath(runs([10, 20, null, 30], 100, plot), plot.bottom);
    expect(area.match(/Z/g)).toHaveLength(1);
    expect(area).toContain('110.0Z');
  });

  it('snaps a hairline to whole device pixels', () => {
    expect(crisp(154, 1)).toBe(154.5);
    expect(crisp(154.2, 1)).toBe(154.5);
    expect(crisp(154, 2)).toBe(154.25);
  });

  it('finds the largest finite value of all series', () => {
    expect(
      maxOf([
        [1, null, 3],
        [Number.NaN, 7],
      ]),
    ).toBe(7);
    expect(maxOf([])).toBe(0);
  });
});
