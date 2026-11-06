import { describe, expect, it } from 'vitest';

import { FIT_SCALE_GB, GPU_MARK_GB, fitBarGeometry, railWidths } from './memory';

describe('the fit bar', () => {
  it('fit_bar_uses_the_fixed_scale_and_marks_32gb', () => {
    expect(FIT_SCALE_GB).toBe(128);
    expect(GPU_MARK_GB).toBe(32);

    const small = fitBarGeometry(22.1, 0);
    const split = fitBarGeometry(14, 56);
    // The same number of GB is the same width in every row of a view.
    expect(small.gpuPct).toBeCloseTo((22.1 / 128) * 100, 5);
    expect(split.gpuPct).toBeCloseTo((14 / 128) * 100, 5);
    expect(split.ramPct).toBeCloseTo((56 / 128) * 100, 5);
    // The mark sits at 32 GB of 128: a quarter of the track, in every row.
    expect(small.markPct).toBe(25);
    expect(split.markPct).toBe(25);
  });

  it('never runs past the track, and draws nothing for a missing size', () => {
    const over = fitBarGeometry(100, 100);
    expect(over.gpuPct + over.ramPct).toBeLessThanOrEqual(100);
    expect(fitBarGeometry(-4, -1)).toEqual({ gpuPct: 0, ramPct: 0, markPct: 25 });
    expect(fitBarGeometry(500, 0).gpuPct).toBe(100);
  });
});

describe('the memory rail', () => {
  it('sizes segments in proportion to the pool capacity', () => {
    const widths = railWidths(
      [
        { kind: 'weights', amount: 21.4 },
        { kind: 'cache', amount: 4.1 },
      ],
      32,
    );
    expect(widths[0]?.widthPct).toBeCloseTo(66.875, 3);
    expect(widths[1]?.widthPct).toBeCloseTo(12.8125, 3);
  });

  it('rescales to the total when it does not fit, so the over-capacity part is drawn', () => {
    const widths = railWidths(
      [
        { kind: 'weights', amount: 21.4 },
        { kind: 'cache', amount: 8.6 },
        { kind: 'over', amount: 3.1 },
      ],
      32,
    );
    const sum = widths.reduce((total, width) => total + width.widthPct, 0);
    expect(sum).toBeCloseTo(100, 5);
    expect(widths[2]?.widthPct).toBeGreaterThan(0);
  });

  it('draws zero widths for an empty pool', () => {
    expect(railWidths([{ kind: 'weights', amount: 0 }], 0)).toEqual([{ kind: 'weights', widthPct: 0 }]);
  });
});
