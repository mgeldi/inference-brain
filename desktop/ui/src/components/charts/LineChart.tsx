import { Table2, ChartLine } from 'lucide-react';
import type { PointerEvent, ReactNode, RefObject } from 'react';
import { useEffect, useId, useRef, useState } from 'react';

import { cn } from '../../lib/cn';
import { Button, IconButton } from '../ui/Button';
import { InlineEmpty } from '../ui/EmptyState';
import {
  areaPath,
  crisp,
  endPoint,
  linePath,
  maxOf,
  nearestIndex,
  niceAxis,
  runs,
  scaleX,
  scaleY,
  type Plot,
} from './path';

export interface ChartSeries {
  readonly id: string;
  /** The series' name, in the legend and the table header. */
  readonly label: string;
  /** Evenly spaced samples, oldest first; `null` is a gap. */
  readonly values: readonly (number | null)[];
}

/** The colour a lone series draws in: iris by default, `series-3` where the data is another kind of quantity (energy). */
export type ChartAccent = 'iris' | 'series-3';

export interface ChartTableText {
  /** "Show as table" / "Show as chart". */
  readonly showTable: string;
  readonly showChart: string;
  /** The first column's header ("Time"). */
  readonly timeHeader: string;
  /** The time of sample `index`, as the caller writes it ("1m 30s ago"). */
  readonly rowLabel: (index: number) => string;
}

interface LineChartProps {
  readonly series: readonly ChartSeries[];
  /** Height in px; default `--ib-chart-h` (176). */
  readonly height?: number;
  /** Reads the numbers: "Decode speed, last five minutes: now 128, average 112.6, peak 131.2". */
  readonly summary: string;
  /** The two labels under the axis, at its ends ("5 min ago", "Now"). */
  readonly startLabel: string;
  readonly endLabel: string;
  /** A tick or a table value, formatted for the locale. */
  readonly formatValue: (value: number) => string;
  /** The crosshair tooltip's content for sample `index`. */
  readonly tooltip: (index: number) => ReactNode;
  /** Shown in place of the data when there is none ("No requests yet"). */
  readonly empty: string;
  /** The axis ceiling to draw while there is no data, so the frame keeps its size. */
  readonly emptyAxisMax?: number;
  readonly table: ChartTableText;
  /** The colour of a lone series and its wash (several series always take series-1 to series-5). */
  readonly accent?: ChartAccent;
  readonly className?: string;
}

/** The layout constants of DESIGN.md "Data Visualisation": y ticks at the right edge, labels under the axis. */
const RIGHT_INSET = 34;
const TOP_INSET = 6;
const BOTTOM_INSET = 22;
const DEFAULT_HEIGHT = 176;
const DEFAULT_WIDTH = 600;

const STROKE_CLASS = ['stroke-series-1', 'stroke-series-2', 'stroke-series-3', 'stroke-series-4', 'stroke-series-5'] as const;
const FILL_CLASS = ['fill-series-1', 'fill-series-2', 'fill-series-3', 'fill-series-4', 'fill-series-5'] as const;

const ACCENT: Readonly<Record<ChartAccent, { readonly stroke: string; readonly fill: string; readonly wash: string }>> = {
  iris: { stroke: 'stroke-iris', fill: 'fill-iris', wash: 'var(--ib-iris)' },
  'series-3': { stroke: 'stroke-series-3', fill: 'fill-series-3', wash: 'var(--ib-series-3)' },
};

/** One series draws in its accent (iris by default); two or more take series-1 to series-5 in a fixed order. */
function strokeClass(index: number, total: number, accent: ChartAccent): string {
  return total === 1 ? ACCENT[accent].stroke : (STROKE_CLASS[index] ?? 'stroke-mem-engine');
}

function fillClass(index: number, total: number, accent: ChartAccent): string {
  return total === 1 ? ACCENT[accent].fill : (FILL_CLASS[index] ?? 'fill-mem-engine');
}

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

/** The numbers of a chart as a table, one row per sample. `nullText` stands in a cell with no value (a bar chart says "not measured"). */
export function ChartTable({ series, table, formatValue, nullText }: Pick<LineChartProps, 'series' | 'table' | 'formatValue'> & { readonly nullText?: string }) {
  const count = series[0]?.values.length ?? 0;
  return (
    <div className="max-h-(--ib-chart-h) overflow-auto rounded-lg border border-line">
      <table className="w-full border-separate border-spacing-0 text-left text-xs">
        <thead>
          <tr>
            <th scope="col" className="sticky top-0 h-(--ib-row-head) border-b border-line bg-panel px-3 font-normal text-fg-3">
              {table.timeHeader}
            </th>
            {series.map((entry) => (
              <th key={entry.id} scope="col" className="sticky top-0 h-(--ib-row-head) border-b border-line bg-panel px-3 text-right font-normal text-fg-3">
                {entry.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: count }, (_, index) => (
            <tr key={index} className="hover:bg-hover">
              <th scope="row" className="h-7 border-b border-line px-3 text-left font-normal text-fg-2">
                {table.rowLabel(index)}
              </th>
              {series.map((entry) => {
                const value = entry.values[index];
                return (
                  <td key={entry.id} className="border-b border-line px-3 text-right tabular-nums">
                    {value === null || value === undefined ? (nullText ?? null) : formatValue(value)}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/**
 * A quiet line chart in plain SVG: hairline grid, y ticks at the right edge, labels only at the
 * ends, one 2 px line with a fading wash (iris) or up to five series in fixed colours, an end dot
 * with a ring, a crosshair and a tooltip on hover. It reads as an image with a summary and offers
 * a table of the same numbers. Live data redraws in place; nothing tweens.
 */
export function LineChart({
  series,
  height = DEFAULT_HEIGHT,
  summary,
  startLabel,
  endLabel,
  formatValue,
  tooltip,
  empty,
  emptyAxisMax = 100,
  table,
  accent = 'iris',
  className,
}: LineChartProps) {
  const [wrapper, width] = useWidth();
  const [hover, setHover] = useState<number | null>(null);
  const [view, setView] = useState<'chart' | 'table'>('chart');
  const washId = useId();

  const plot: Plot = { left: 0, right: Math.max(0, width - RIGHT_INSET), top: TOP_INSET, bottom: height - BOTTOM_INSET };
  const dataMax = maxOf(series.map((entry) => entry.values));
  const axis = niceAxis(dataMax > 0 ? dataMax : emptyAxisMax);
  const dpr = typeof window === 'undefined' ? 1 : window.devicePixelRatio;
  const drawn = series.map((entry) => runs(entry.values, axis.max, plot));
  const hasData = drawn.some((chartRuns) => chartRuns.length > 0);
  const count = series[0]?.values.length ?? 0;

  const onMove = (event: PointerEvent<SVGRectElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    setHover(nearestIndex(event.clientX - box.left, count, plot));
  };

  const hoverX = hover === null ? 0 : scaleX(hover, count, plot);
  const hoverValue = hover === null ? undefined : series[0]?.values[hover];
  const hoverY = hoverValue === null || hoverValue === undefined ? 0 : scaleY(hoverValue, axis.max, plot);

  return (
    <div className={className}>
      {view === 'table' ? (
        <>
          <ChartTable series={series} table={table} formatValue={formatValue} />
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
            {hasData && series.length === 1 ? (
              <>
                <defs>
                  <linearGradient id={washId} x1="0" x2="0" y1="0" y2="1">
                    <stop offset="0" style={{ stopColor: ACCENT[accent].wash, stopOpacity: 'var(--ib-chart-wash)' }} />
                    <stop offset="1" style={{ stopColor: ACCENT[accent].wash }} stopOpacity={0} />
                  </linearGradient>
                </defs>
                <path d={areaPath(drawn[0] ?? [], plot.bottom)} fill={`url(#${washId})`} />
              </>
            ) : null}
            {series.map((entry, index) =>
              (drawn[index]?.length ?? 0) === 0 ? null : (
              <path
                key={entry.id}
                d={linePath(drawn[index] ?? [])}
                fill="none"
                strokeWidth={2}
                strokeLinejoin="round"
                strokeLinecap="round"
                className={strokeClass(index, series.length, accent)}
              />
              ),
            )}
            {series.map((entry, index) => {
              const end = endPoint(drawn[index] ?? []);
              return end === null ? null : (
                <circle key={entry.id} cx={end.x} cy={end.y} r={4} strokeWidth={2} className={cn('stroke-surface', fillClass(index, series.length, accent))} />
              );
            })}
            {hasData && hover !== null && hoverValue !== null && hoverValue !== undefined ? (
              <g>
                <line x1={hoverX} x2={hoverX} y1={plot.top} y2={plot.bottom} className="stroke-line-strong" strokeWidth={1} shapeRendering="crispEdges" />
                <circle cx={hoverX} cy={hoverY} r={4} strokeWidth={2} className={cn('stroke-surface', fillClass(0, series.length, accent))} />
              </g>
            ) : null}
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
          {hasData ? null : (
            <InlineEmpty className="absolute inset-[0_34px_22px_0] px-6">{empty}</InlineEmpty>
          )}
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
