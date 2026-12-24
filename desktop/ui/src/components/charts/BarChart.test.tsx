import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { TooltipProvider } from '../ui/Tooltip';
import { BarChart } from './BarChart';
import { ChartTable } from './ChartTable';
import { MAX_BAR_WIDTH, bandIndex, bandWidth, bars, niceAxis, type Plot } from './path';

const plot: Plot = { left: 0, right: 100, top: 10, bottom: 110 };
const text = {
  showTable: 'Show as table',
  showChart: 'Show as chart',
  timeHeader: 'Time',
  rowLabel: (index: number): string => `day ${String(index + 1)}`,
};

describe('bar_chart_geometry', () => {
  it('gives every value its own band and centres a bar of 70 % of it in the band', () => {
    const drawn = bars([50, 100, 20, 80], 100, plot);

    expect(bandWidth(4, plot)).toBe(25);
    expect(drawn).toHaveLength(4);
    expect(drawn[0]).toEqual({ index: 0, x: 3.75, y: 60, width: 17.5, height: 50 });
    expect(drawn[1]).toEqual({ index: 1, x: 28.75, y: 10, width: 17.5, height: 100 });
  });

  it('never draws a slab for a few values, nor a bar thinner than a pixel for many', () => {
    expect(bars([1], 1, plot)[0]?.width).toBe(MAX_BAR_WIDTH);
    expect(bars(Array.from({ length: 400 }, () => 1), 1, plot)[0]?.width).toBe(1);
  });

  it('draws no bar for a value that was not measured, and a 1 px mark for a measured zero', () => {
    const drawn = bars([null, 0, 30, Number.NaN], 100, plot);

    expect(drawn.map((bar) => bar.index)).toEqual([1, 2]);
    expect(drawn[0]).toMatchObject({ y: 109, height: 1 });
    expect(drawn[1]?.height).toBe(30);
  });

  it('clamps a value above the axis to its top and finds the band of a pointer', () => {
    expect(bars([500], 100, plot)[0]).toMatchObject({ y: 10, height: 100 });
    expect(bandIndex(49, 4, plot)).toBe(1);
    expect(bandIndex(-30, 4, plot)).toBe(0);
    expect(bandIndex(999, 4, plot)).toBe(3);
    expect(bandIndex(10, 1, plot)).toBe(0);
  });

  it('scales to a round axis, as the line chart does', () => {
    expect(niceAxis(0.8).max).toBe(1);
    expect(niceAxis(0.8).ticks).toEqual([0, 0.2, 0.4, 0.6, 0.8, 1]);
  });
});

describe('bar_chart_markup', () => {
  const props = {
    label: 'Cost, CPU and GPU together',
    summary: 'Cost, CPU and GPU together, November 2026: total €12.40, highest €0.80 on Nov 14',
    startLabel: 'Nov 1',
    endLabel: 'Nov 30',
    formatValue: (value: number): string => `€${value.toFixed(2)}`,
    tooltip: () => null,
    empty: 'Nothing was measured in this period',
    notMeasured: 'not measured',
    table: text,
  };

  it('is an image with a summary, one bar per measured bucket, and a way to the table', () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <BarChart {...props} values={[0.2, null, 0.8, 0]} />
      </TooltipProvider>,
    );

    expect(html).toContain('role="img"');
    expect(html).toContain(`aria-label="${props.summary}"`);
    expect(html.match(/data-bar/g)).toHaveLength(3);
    expect(html).toContain('fill-series-3');
    expect(html).not.toContain('fill-series-1');
    expect(html).toContain('aria-label="Show as table"');
    expect(html).toContain('Nov 1');
    expect(html).toContain('Nov 30');
    expect(html).not.toContain(props.empty);
  });

  it('keeps its frame and says why when nothing was measured', () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <BarChart {...props} values={[null, null, null]} />
      </TooltipProvider>,
    );

    expect(html).toContain(props.empty);
    expect(html).not.toContain('data-bar');
    expect(html).not.toContain('aria-label="Show as table"');
  });

  it('writes the table with a word for a bucket nothing was measured in, and 0 as a figure', () => {
    const html = renderToStaticMarkup(
      <ChartTable series={[{ id: 'bars', label: 'Cost', values: [0.2, null, 0] }]} table={text} formatValue={props.formatValue} nullText={props.notMeasured} />,
    );

    expect(html).toContain('day 1');
    expect(html).toContain('€0.20');
    expect(html).toContain('not measured');
    expect(html).toContain('€0.00');
    expect(html.match(/<tr/g)).toHaveLength(4);
  });
});
