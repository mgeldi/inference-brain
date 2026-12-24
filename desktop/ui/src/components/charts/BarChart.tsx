import { ChartLine, Table2 } from 'lucide-react';
import type { PointerEvent, ReactNode, RefObject } from 'react';
import { useEffect, useRef, useState } from 'react';

import { cn } from '../../lib/cn';
import { Button, IconButton } from '../ui/Button';
import { InlineEmpty } from '../ui/EmptyState';
import { ChartTable, type ChartTableText } from './ChartTable';
import { bandIndex, bandWidth, bars, crisp, maxOf, niceAxis, scaleY, type Plot } from './path';

interface BarChartProps {
  /** The bars' name, in the table header. */
  readonly label: string;
  /** One value per bucket, oldest first; `null` is a bucket nothing was measured in (no bar), 0 is a measured nothing (a 1 px mark). */
  readonly values: readonly (number | null)[];
  /** Height in px; default 176. */
  readonly height?: number;
  /** Reads the numbers: "Cost, CPU and GPU together, November 2026: total €12.40, highest €0.80 on 14 Nov". */
  readonly summary: string;
  /** The two labels under the axis, at its ends ("1 Nov", "30 Nov"). */
  readonly startLabel: string;
  readonly endLabel: string;
  /** A tick or a table value, formatted for the locale and the unit. */
  readonly formatValue: (value: number) => string;
  /** The hover tooltip's content for bucket `index`. */
  readonly tooltip: (index: number) => ReactNode;
  /** Shown in place of the bars when there is nothing to draw ("Nothing was measured in this period"). */
  readonly empty: string;
  /** The axis ceiling to draw while there is no data, so the frame keeps its size. */
  readonly emptyAxisMax?: number;
  /** What a bucket with no value says in the table ("not measured"). */
  readonly notMeasured: string;
  /** How many values the table lists; the rest lie in the future of a period that has only begun and are frame, not data. All by default. */
  readonly rows?: number;
  readonly table: ChartTableText;
  readonly className?: string;
}

/** The layout constants of DESIGN.md "Data Visualisation", as the line chart's: y ticks at the right edge, labels under the axis. */
const RIGHT_INSET = 34;
const TOP_INSET = 6;
const BOTTOM_INSET = 22;
const DEFAULT_HEIGHT = 176;
const DEFAULT_WIDTH = 600;

function useWidth(): [RefObject<HTMLDivElement | null>, number] {
  const ref = useRef<HTMLDivElement | null>(null);
  const [width, setWidth] = useState(DEFAULT_WIDTH);
  useEffect(() => {
    const element = ref.current;
    if (element === null) return undefined;
    const observer = new ResizeObserver(([entry]) => {
      if (entry !== undefined && entry.contentRect.width > 0) setWidth(Math.round(entry.contentRect.width));
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);
  return [ref, width];
}

/**
 * A quiet bar chart in plain SVG, the line chart's sibling for quantities that belong to a period
 * (the cost of each day): hairline grid, y ticks at the right edge, labels only at the ends, one
 * series in `series-3` (the Copper Rule keeps copper for context, so energy never takes a second
 * colour). A bucket nothing was measured in has no bar and the table says "not measured"; a measured
 * 0 is a 1 px mark on the baseline. It reads as an image with a summary, offers a table of the same
 * numbers and a tooltip on hover. Nothing tweens.
 */
export function BarChart({
  label,
  values,
  height = DEFAULT_HEIGHT,
  summary,
  startLabel,
  endLabel,
  formatValue,
  tooltip,
  empty,
  emptyAxisMax = 1,
  notMeasured,
  rows,
  table,
  className,
}: BarChartProps) {
  const [wrapper, width] = useWidth();
  const [hover, setHover] = useState<number | null>(null);
  const [view, setView] = useState<'chart' | 'table'>('chart');

  const plot: Plot = { left: 0, right: Math.max(0, width - RIGHT_INSET), top: TOP_INSET, bottom: height - BOTTOM_INSET };
  const dataMax = maxOf([values]);
  const axis = niceAxis(dataMax > 0 ? dataMax : emptyAxisMax);
  const dpr = typeof window === 'undefined' ? 1 : window.devicePixelRatio;
  const drawn = bars(values, axis.max, plot);
  const hasData = drawn.length > 0;
  const count = values.length;

  const onMove = (event: PointerEvent<SVGRectElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    setHover(bandIndex(event.clientX - box.left, count, plot));
  };

  const hoverValue = hover === null ? undefined : values[hover];
  const band = bandWidth(count, plot);
  const hoverX = hover === null ? 0 : plot.left + hover * band + band / 2;
  const hoverY = hoverValue === null || hoverValue === undefined ? 0 : scaleY(hoverValue, axis.max, plot);

  return (
    <div className={className}>
      {view === 'table' ? (
        <>
          <ChartTable series={[{ id: 'bars', label, values: rows === undefined ? values : values.slice(0, rows) }]} table={table} formatValue={formatValue} nullText={notMeasured} />
          <div className="mt-2 flex justify-end">
            <Button
              variant="ghost"
              size="sm"
              icon={ChartLine}
              aria-pressed
              onClick={() => {
                setView('chart');
              }}
            >
              {table.showChart}
            </Button>
          </div>
        </>
      ) : (
        <div ref={wrapper} className="group/chart relative" style={{ height }}>
          <svg viewBox={`0 0 ${String(width)} ${String(height)}`} role="img" aria-label={summary} className="block h-full w-full overflow-visible">
            {axis.ticks.map((tick) => {
              const y = crisp(scaleY(tick, axis.max, plot), dpr);
              return (
                <g key={tick}>
                  <line x1={0} x2={plot.right} y1={y} y2={y} className="stroke-line" strokeWidth={1} shapeRendering="crispEdges" />
                  <text x={width} y={y + 3.5} textAnchor="end" className="fill-fg-3 font-sans text-[11px] tabular-nums">
                    {formatValue(tick)}
                  </text>
                </g>
              );
            })}
            <text x={0} y={height - 4} className="fill-fg-3 font-sans text-[11px]">
              {startLabel}
            </text>
            <text x={plot.right} y={height - 4} textAnchor="end" className="fill-fg-3 font-sans text-[11px]">
              {endLabel}
            </text>
            {drawn.map((bar) => (
              <rect
                key={bar.index}
                x={bar.x}
                y={bar.y}
                width={bar.width}
                height={bar.height}
                rx={Math.min(2, bar.width / 2)}
                data-bar
                className={cn('fill-series-3 transition-opacity duration-(--ib-duration-fast)', hover !== null && hover !== bar.index && 'opacity-60')}
              />
            ))}
            {hasData ? (
              <rect
                x={0}
                y={plot.top}
                width={plot.right}
                height={plot.bottom - plot.top}
                fill="transparent"
                onPointerMove={onMove}
                onPointerLeave={() => {
                  setHover(null);
                }}
              />
            ) : null}
          </svg>
          {hasData ? null : <InlineEmpty className="absolute inset-[0_34px_22px_0] px-6">{empty}</InlineEmpty>}
          {hasData ? (
            <IconButton
              icon={Table2}
              label={table.showTable}
              pressed={false}
              dense
              small
              onClick={() => {
                setView('table');
              }}
              className="absolute right-0 -bottom-1.5 opacity-0 transition-opacity duration-(--ib-duration-fast) group-focus-within/chart:opacity-100 group-hover/chart:opacity-100 focus-visible:opacity-100"
            />
          ) : null}
          {hasData && hover !== null && hoverValue !== null && hoverValue !== undefined ? (
            <div
              className="pointer-events-none absolute rounded-md bg-surface-2 px-2 py-1.5 text-xs leading-4 whitespace-nowrap shadow-pop [&_b]:font-semibold [&_b]:tabular-nums"
              style={{ left: hoverX, top: hoverY, transform: 'translate(-50%, calc(-100% - 12px))' }}
            >
              {tooltip(hover)}
            </div>
          ) : null}
        </div>
      )}
    </div>
  );
}
