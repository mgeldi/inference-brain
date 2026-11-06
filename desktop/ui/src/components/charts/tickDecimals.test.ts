import { describe, expect, it } from 'vitest';

import { niceAxis, tickDecimals } from './path';

describe('tick_decimals_read_every_tick_exactly', () => {
  it('needs none for whole ticks, one for halves and tenths, two for quarters of a tenth', () => {
    expect(tickDecimals([0, 50, 100, 150, 200, 250])).toBe(0);
    expect(tickDecimals([0, 2.5, 5, 7.5, 10, 12.5])).toBe(1);
    expect(tickDecimals([0, 0.2, 0.4, 0.6, 0.8, 1])).toBe(1);
    expect(tickDecimals([0, 0.25, 0.5, 0.75, 1])).toBe(2);
  });

  it('a label never rounds a tick onto its neighbour: the ticks of every axis stay distinct', () => {
    for (const dataMax of [0.004, 0.8, 7.4, 11, 46, 66.1, 131, 227.5, 251, 999]) {
      const axis = niceAxis(dataMax);
      const decimals = tickDecimals(axis.ticks);
      const labels = axis.ticks.map((tick) => tick.toFixed(decimals));
      expect(new Set(labels).size, `axis of ${String(dataMax)}`).toBe(axis.ticks.length);
      for (const [index, label] of labels.entries()) expect(Number(label), `axis of ${String(dataMax)}`).toBeCloseTo(axis.ticks[index] ?? Number.NaN, 9);
    }
  });
});
