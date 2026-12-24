// A time chart that fits, zooms and reads as a trend: the Activity screen's chart, drawn by uPlot.
// The component owns the uPlot instance (create / setData / setSize / destroy) and nothing else;
// every state stays React's: the page's zoom comes in as a prop and goes out through `onZoom`, and
// every way of changing it is computed by `zoom.ts`. A drag across the plot selects a time span (the
// page zooms every chart of the group to it); the card's own toolbar above the plot (the span, ‹ ⊖ › ✕)
// zooms out, moves the window and resets it; Ctrl + wheel and a pinch zoom around the pointer,
// Shift + drag, Shift + wheel and a sideways swipe move the window, and Shift + an arrow moves it with
// focus; "-" zooms out and Esc resets from the keyboard, double-click resets. A plain wheel scrolls the
// page. While the chart is not zoomed, hovering it says how to zoom, under the chart. One cursor and
// one tooltip per chart follow the same moment on every chart (uPlot `cursor.sync`), the y axis
// re-fits to the visible data with `niceAxis` (the scale, the grid lines and the labels all come from
// that one axis, a label per tick in the window's number
// format), and the page tokens decide every colour (a theme change redraws). A gap is `null` in the
// data, never `NaN`: uPlot breaks the line at a `null` and would draw across a `NaN`. Like the SVG
// chart it is a focusable `img` with a summary: ←/→ move the cursor one sample, and it offers the same
// table view, whose toggle sits at the right end of the legend row the card passes in.
import { ChartLine, ChevronLeft, ChevronRight, Table2, X, ZoomOut } from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import uPlot from 'uplot';
import 'uplot/dist/uPlot.min.css';
import './time-chart.css';

import { cn } from '../../lib/cn';
import { Button, IconButton } from '../ui/Button';
import { InlineEmpty } from '../ui/EmptyState';
import { ChartTable, type ChartTableText } from './ChartTable';
import { windowAt } from './glide';
import { LiveDraw, type Reading } from './liveDraw';
import { MAX_BAR_WIDTH, niceAxis, tickDecimals } from './path';
import { panStepMs, panZoom, selectZoom, zoomBy, zoomFactor, zoomOut, type ZoomWindow } from './zoom';

/** One series. `points` are the small muted sample dots, `line` the trend, `bars` a quantity per bucket. */
export interface TimeChartSeries {
  readonly id: string;
  /** The series' name, in the tooltip and the table header. */
  readonly label: string;
  /** The value at each time (all series share `times`); `null` is a gap. */
  readonly values: readonly (number | null)[];
  readonly kind: 'points' | 'line' | 'bars';
  readonly color: 'iris' | 'series-3';
}

/** The zoom of a page and the words of its controls; a chart without one is looked at, not worked with. */
export interface Zooming {
  /** The window the page has zoomed to; `null` shows the whole span. */
  readonly zoom: ZoomWindow | null;
  /** A drag selected a span, a wheel zoomed, a pan moved it, the toolbar / Esc / double-click reset. */
  readonly onZoom: (zoom: ZoomWindow | null) => void;
  /** The window's span in the page's time format ("09:53–10:04"), in the chart's own toolbar. */
  readonly span: string;
  /** The name of that toolbar for a screen reader. */
  readonly controls: string;
  /** The ‹ / ⊖ / › / ✕ buttons: their accessible names. */
  readonly panLeftLabel: string;
  readonly zoomOutLabel: string;
  readonly panRightLabel: string;
  readonly resetLabel: string;
  /** The quiet line beside the toolbar, while zoomed: what moves the window. */
  readonly panHint: string;
  /** The quiet line under the chart, while it is not zoomed: how to zoom. */
  readonly zoomHint: string;
}

/** What makes a chart live: its window ends now and moves with the clock. */
export interface LiveWindow {
  /** The length of the window. */
  readonly spanMs: number;
  /** The value of an answer that runs now: the line reaches the right edge at it. `null` when none runs. */
  readonly head: number | null;
}

interface TimeChartProps {
  /** The time of each sample in ms, oldest first; shared by all series. */
  readonly times: readonly number[];
  readonly series: readonly TimeChartSeries[];
  readonly zooming?: Zooming;
  readonly live: LiveWindow;
  /** Charts sharing this key follow one cursor and each show its own tooltip. */
  readonly syncKey: string;
  /** A value, formatted for the window's locale (German decimal comma), in the tooltip and the table. */
  readonly formatValue: (value: number) => string;
  /** An axis tick with the decimals the axis' step needs (0, 1 or 2), in the window's number format. */
  readonly formatTick: (value: number, decimals: number) => string;
  /** The moment in the tooltip, in the window's time format. */
  readonly formatTime: (ms: number) => string;
  /** The unit named after a value ("tokens/s"). */
  readonly unit: string;
  /** The words where there is no sample (a gap). */
  readonly noData: string;
  /** Reads the chart to a screen reader (current, average, peak). */
  readonly summary: string;
  /** Shown in place of the data when there is none. */
  readonly empty: string;
  /** The axis ceiling to draw while there is no data, so the frame keeps its size. */
  readonly emptyAxisMax?: number;
  /** The two labels under the axis, at its ends. */
  readonly startLabel: string;
  readonly endLabel: string;
  readonly table: ChartTableText;
  /** The card's key under the chart; the table toggle sits at its right end. */
  readonly legend: ReactNode;
  readonly className?: string;
  /** Names the chart in the DOM for its spec, which reads `data-x-from` / `data-x-to`. */
  readonly testId: string;
}

const NO_ZOOM = (): void => undefined;

/**
 * Reads CSS custom properties as the canvas needs them (it takes colours, not `var()`), each once per
 * theme: a style read in every frame costs more than the drawing.
 */
function tokenReader(): ((name: string) => string) & { forget: () => void } {
  const known = new Map<string, string>();
  const read = (name: string): string => {
    const value = known.get(name) ?? getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    known.set(name, value);
    return value;
  };
  return Object.assign(read, { forget: () => { known.clear(); } });
}

/** `#rrggbb` (the shape the colour tokens are) as `rgba(…, alpha)`. */
function withAlpha(hex: string, alpha: number): string {
  const digits = hex.replace('#', '');
  const value = Number.parseInt(digits.slice(0, 6), 16);
  if (digits.length < 6 || !Number.isFinite(value)) return hex;
  return `rgba(${String((value >> 16) & 255)}, ${String((value >> 8) & 255)}, ${String(value & 255)}, ${String(alpha)})`;
}

const FONT = '11px "Inter Variable", Inter, ui-sans-serif, system-ui, sans-serif';
/** The least height of the plot, and the width of the axis at the right edge. */
const MIN_HEIGHT = 180;
const AXIS_WIDTH = 44;

/** How many times a series stops and starts again over the whole data: the gaps a line is broken by. */
function breaksOf(values: ArrayLike<number | null>): number {
  let breaks = 0;
  let seen = false;
  let open = false;
  for (const value of Array.from(values)) {
    if (value === null) open = seen;
    else {
      if (open) breaks += 1;
      seen = true;
      open = false;
    }
  }
  return breaks;
}

/**
 * What the canvas drew, as attributes of the host: the y axis' ticks and the text drawn beside them
 * (uPlot keeps both on the axis after it asks `splits` and `values`; the pinned 1.6.32 names them
 * `_splits` and `_values`), the y scale's top, how many samples of the first series lie in the visible
 * window, the highest value of any series there, and how many times the line series is broken by a
 * gap. The axis is canvas text, so a spec has no DOM to read: these are its read-back, not a pixel
 * comparison.
 */
function publishView(element: HTMLElement, self: uPlot, kinds: readonly TimeChartSeries['kind'][]): void {
  const xs = self.data[0] as ArrayLike<number>;
  const from = self.scales.x?.min ?? Number.NEGATIVE_INFINITY;
  const to = self.scales.x?.max ?? Number.POSITIVE_INFINITY;
  let samples = 0;
  let highest = 0;
  let breaks = 0;
  self.data.slice(1).forEach((ys, row) => {
    if (kinds[row] === 'line') breaks = Math.max(breaks, breaksOf(ys as ArrayLike<number | null>));
    ys.forEach((value, index) => {
      const at = xs[index] ?? Number.NaN;
      if (value === null || value === undefined || at < from || at > to) return;
      if (row === 0) samples += 1;
      highest = Math.max(highest, value);
    });
  });
  const axis = self.axes[1] as unknown as { _splits?: ArrayLike<number>; _values?: ArrayLike<unknown> } | undefined;
  element.setAttribute('data-y-ticks', Array.from(axis?._splits ?? []).join(','));
  element.setAttribute('data-y-labels', Array.from(axis?._values ?? [], String).join('|'));
  element.setAttribute('data-y-max', String(self.scales.y?.max ?? ''));
  element.setAttribute('data-view-samples', String(samples));
  element.setAttribute('data-view-max', String(highest));
  element.setAttribute('data-line-breaks', String(breaks));
}

/** What the gestures read: the chart's current props, kept in a ref so the bindings stay once. */
interface LiveZoom {
  readonly current: {
    readonly zoom: ZoomWindow | null;
    readonly onZoom: (zoom: ZoomWindow | null) => void;
    readonly fromMs: number;
    readonly toMs: number;
  };
}

/** The milliseconds per pixel of the window the chart shows: how far a drag, a wheel and a swipe move. */
function msPerPxOf(instance: uPlot, open: ZoomWindow | null, fromMs: number, toMs: number): number {
  const span = open === null ? toMs - fromMs : open.toMs - open.fromMs;
  return span / Math.max(1, instance.bbox.width);
}

/**
 * The gestures that move the window of a chart, bound on its host (the plot's own element): Ctrl +
 * wheel — and a pinch on a touchpad, which arrives as Ctrl + wheel — zooms around the pointer's time;
 * Shift + wheel and a sideways swipe move the window; Shift + drag moves it, and the cursor is a grab
 * hand while Shift is held over a zoomed plot. A plain wheel is left to the page (it scrolls), a plain
 * drag to uPlot's zoom selection. The pan is taken in the capture phase of `mousedown`, so uPlot
 * never sees the drag a Shift + drag is. Returns the tear-down.
 */
function bindZoomGestures(element: HTMLElement, instance: uPlot, live: LiveZoom): () => void {
  /** The moment under the pointer, in ms, on the scale the chart draws. */
  const timeAt = (clientX: number): number => instance.posToVal(clientX - element.getBoundingClientRect().left, 'x') * 1000;
  const msPerPx = (): number => msPerPxOf(instance, live.current.zoom, live.current.fromMs, live.current.toMs);

  let shiftHeld = false;
  let overPlot = false;
  let panning: { readonly fromX: number; readonly start: ZoomWindow } | null = null;
  /** The grab hand over a zoomed plot while Shift is held, the closed hand while the window is moving. */
  const setCursor = (): void => {
    element.dataset.panCursor = panning !== null ? 'grabbing' : shiftHeld && overPlot && live.current.zoom !== null ? 'grab' : '';
  };

  const onWheel = (event: WheelEvent): void => {
    const { zoom: open, fromMs, toMs, onZoom } = live.current;
    if (event.ctrlKey) {
      event.preventDefault();
      onZoom(zoomBy(open, timeAt(event.clientX), zoomFactor(event.deltaY), fromMs, toMs));
      return;
    }
    const sideways = Math.abs(event.deltaX) > Math.abs(event.deltaY);
    if (open === null || (!event.shiftKey && !sideways)) return;
    event.preventDefault();
    // The content follows the wheel: a swipe to the right shows the earlier time.
    onZoom(panZoom(open, -(sideways ? event.deltaX : event.deltaY) * msPerPx(), fromMs, toMs));
  };

  const onPanDown = (event: MouseEvent): void => {
    const open = live.current.zoom;
    if (event.button !== 0 || !event.shiftKey || open === null) return;
    // uPlot binds `mousedown` on its own overlay: taken in the capture phase, its selection never starts.
    event.stopPropagation();
    panning = { fromX: event.clientX, start: open };
    setCursor();
  };

  const onPanMove = (event: MouseEvent): void => {
    const drag = panning;
    if (drag === null) return;
    const { fromMs, toMs, onZoom } = live.current;
    onZoom(panZoom(drag.start, -(event.clientX - drag.fromX) * msPerPx(), fromMs, toMs));
  };

  const endPan = (): void => {
    if (panning === null) return;
    panning = null;
    setCursor();
  };

  const onShift = (event: KeyboardEvent): void => {
    if (event.key !== 'Shift') return;
    shiftHeld = event.type === 'keydown';
    setCursor();
  };
  const onEnter = (): void => {
    overPlot = true;
    setCursor();
  };
  const onLeave = (): void => {
    overPlot = false;
    endPan();
  };
  const onBlur = (): void => {
    shiftHeld = false;
    onLeave();
  };

  element.addEventListener('wheel', onWheel, { passive: false });
  element.addEventListener('mousedown', onPanDown, true);
  element.addEventListener('pointerenter', onEnter);
  element.addEventListener('pointerleave', onLeave);
  window.addEventListener('mousemove', onPanMove);
  window.addEventListener('mouseup', endPan);
  window.addEventListener('pointercancel', endPan);
  window.addEventListener('keydown', onShift);
  window.addEventListener('keyup', onShift);
  window.addEventListener('blur', onBlur);

  return () => {
    element.removeEventListener('wheel', onWheel);
    element.removeEventListener('mousedown', onPanDown, true);
    element.removeEventListener('pointerenter', onEnter);
    element.removeEventListener('pointerleave', onLeave);
    window.removeEventListener('mousemove', onPanMove);
    window.removeEventListener('mouseup', endPan);
    window.removeEventListener('pointercancel', endPan);
    window.removeEventListener('keydown', onShift);
    window.removeEventListener('keyup', onShift);
    window.removeEventListener('blur', onBlur);
  };
}

/** The chart. */
export function TimeChart({
  times,
  series,
  zooming,
  live: { spanMs, head },
  syncKey,
  formatValue,
  formatTick,
  formatTime,
  unit,
  noData,
  summary,
  empty,
  emptyAxisMax = 150,
  startLabel,
  endLabel,
  table,
  legend,
  className,
  testId,
}: TimeChartProps) {
  const host = useRef<HTMLDivElement | null>(null);
  const chart = useRef<uPlot | null>(null);
  const mover = useRef<LiveDraw | null>(null);
  const [view, setView] = useState<'chart' | 'table'>('chart');
  const zoom = zooming?.zoom ?? null;
  const onZoom = zooming?.onZoom ?? NO_ZOOM;
  // The window as this render sees it; between two renders `LiveDraw` moves it on with the clock.
  const { fromMs, toMs } = windowAt(Date.now(), spanMs);

  /** What the uPlot callbacks read: the latest props, without re-creating the chart. */
  const live = useRef({
    series,
    zoom,
    formatValue,
    formatTick,
    formatTime,
    unit,
    noData,
    onZoom,
    emptyAxisMax,
    fromMs,
    toMs,
  });
  useEffect(() => {
    live.current = {
      series,
      zoom,
      formatValue,
      formatTick,
      formatTime,
      unit,
      noData,
      onZoom,
      emptyAxisMax,
      fromMs,
      toMs,
    };
  }, [series, zoom, formatValue, formatTick, formatTime, unit, noData, onZoom, emptyAxisMax, fromMs, toMs]);

  // The plot's numbers as uPlot wants them: shared x in seconds, a gap as `null`. uPlot knows `null`
  // (and `undefined`) as "no sample" and breaks the line there; a `NaN` it takes for a value, poisons
  // the scale's min and max with, and draws a line across.
  const reading = useMemo<Reading>(
    () => ({
      xs: times.map((ms) => ms / 1000),
      rows: series.map((entry) => entry.values.map((value) => (value !== null && Number.isFinite(value) ? value : null))),
      kinds: series.map((entry) => entry.kind),
      head,
      spanMs,
      fixed: zoom,
    }),
    [times, series, head, spanMs, zoom],
  );
  const latest = useRef(reading);
  latest.current = reading;
  const zoomable = zooming !== undefined;
  // Only the structure re-creates the chart; data and zoom move it.
  const shape = useMemo(() => `${series.map((entry) => `${entry.id}:${entry.kind}:${entry.color}`).join(',')}|${syncKey}`, [series, syncKey]);
  const hasData = useMemo(() => head !== null || series.some((entry) => entry.values.some((value) => value !== null)), [series, head]);
  // A zoom into a stretch nothing was measured in: the frame stays and says so, rather than going blank.
  const inView = useMemo(
    () => zoom === null || series.some((entry) => entry.values.some((value, index) => value !== null && (times[index] ?? Number.NaN) >= zoom.fromMs && (times[index] ?? Number.NaN) <= zoom.toMs)),
    [series, times, zoom],
  );

  useEffect(() => {
    const element = host.current;
    if (element === null || view !== 'chart') return undefined;
    const colors = live.current.series.map((entry) => entry.color);
    const colorVar = (seriesIdx: number): string => (colors[seriesIdx - 1] === 'series-3' ? '--ib-series-3' : '--ib-iris');
    const rect = element.getBoundingClientRect();
    const tooltip = document.createElement('div');
    tooltip.className = 'ib-chart-tip';
    tooltip.style.display = 'none';
    // The dot on the line the cursor is on (the first line series; bars and sample dots get none).
    const dot = document.createElement('div');
    dot.className = 'ib-chart-dot';
    dot.style.display = 'none';
    // Where the line stands now: its last value, with a slow pulse while an answer runs.
    const end = document.createElement('div');
    end.className = 'ib-chart-end';
    end.hidden = true;
    const token = tokenReader();
    const lineIdx = live.current.series.findIndex((entry) => entry.kind === 'line') + 1;

    /** The tooltip's text: the first series' value (or "no data"), its unit and the moment, then one row per other series. */
    const tipContent = (data: ArrayLike<ArrayLike<number | null>>, index: number): HTMLElement[] => {
      // The first series that has a value names the moment; a trend between two dots speaks for itself.
      let lead = 1;
      while (lead < colors.length && (data[lead]?.[index] ?? null) === null) lead += 1;
      const first = data[lead]?.[index] ?? Number.NaN;
      const head = document.createElement('span');
      const strong = document.createElement('b');
      strong.textContent = Number.isNaN(first) ? live.current.noData : live.current.formatValue(first);
      head.append(strong);
      head.append(Number.isNaN(first) ? ' ' : ` ${live.current.unit} `);
      const when = document.createElement('span');
      when.className = 'ib-chart-tip-time';
      when.textContent = live.current.formatTime((data[0]?.[index] ?? 0) * 1000);
      head.append(when);
      const rows: HTMLElement[] = [];
      for (let idx = lead + 1; idx <= colors.length; idx += 1) {
        const extra = data[idx]?.[index] ?? Number.NaN;
        if (Number.isNaN(extra)) continue;
        const row = document.createElement('span');
        row.className = 'ib-chart-tip-row';
        row.textContent = `${live.current.series[idx - 1]?.label ?? ''} ${live.current.formatValue(extra)}`;
        rows.push(row);
      }
      return [head, ...rows];
    };

    /**
     * Name the moment the cursor is on, for every chart of the sync group: uPlot builds hover
     * elements once, so this keeps the tooltip and the dot current — the moment, each series' value
     * in the window's formats, "no data" for a gap — and moves them, at every cursor event. The
     * tooltip stays inside the plot: it flips below a point near the top and slides in from the sides.
     */
    const setTip = (self: uPlot): void => {
      const index = self.cursor.idx;
      const left = self.cursor.left;
      // uPlot asks for hover points during create, before any data is on the instance.
      const data = self.data as ArrayLike<ArrayLike<number | null>> | undefined;
      if (index === null || index === undefined || left === undefined || left < 0) {
        tooltip.style.display = 'none';
        dot.style.display = 'none';
        return;
      }
      if (data === undefined || data.length < 2) return;
      const x = self.valToPos(data[0]?.[index] ?? 0, 'x');
      const onLine = lineIdx > 0 ? (data[lineIdx]?.[index] ?? null) : null;
      let anchor = onLine;
      for (let idx = 1; anchor === null && idx < data.length; idx += 1) anchor = data[idx]?.[index] ?? null;
      const y = anchor === null ? 12 : self.valToPos(anchor, 'y');
      if (onLine === null) {
        dot.style.display = 'none';
      } else {
        dot.style.background = `var(${colorVar(lineIdx)})`;
        dot.style.left = `${String(Math.round(x))}px`;
        dot.style.top = `${String(Math.round(y))}px`;
        dot.style.display = 'block';
      }
      tooltip.replaceChildren(...tipContent(data, index));
      tooltip.style.display = 'block';
      const width = tooltip.offsetWidth;
      const height = tooltip.offsetHeight;
      const room = self.over.clientWidth;
      tooltip.style.left = `${String(Math.round(Math.min(Math.max(0, x - width / 2), Math.max(0, room - width))))}px`;
      tooltip.style.top = `${String(Math.round(y - 12 - height >= 0 ? y - 12 - height : y + 12))}px`;
    };

    // The y axis: 0 to the `niceAxis` ceiling of the visible data. `range` fits it and the axis draws
    // those same ticks (uPlot's own tick rule would pick others), so the plot, the grid lines and the
    // labels share one scale. `niceAxis` has no fixed point (its ceiling lies above the data), so the
    // axis is computed once, in `range`, and `splits` reads it back.
    let axis = niceAxis(live.current.emptyAxisMax);
    const fit = (_self: uPlot, _min: number | null, max: number | null): uPlot.Range.MinMax => {
      const drawn = max !== null && Number.isFinite(max) ? max : 0;
      const highest = Math.max(drawn, mover.current?.coming ?? 0);
      axis = niceAxis(highest > 0 ? highest : live.current.emptyAxisMax);
      return [0, mover.current?.ceiling(axis.max, drawn) ?? axis.max];
    };

    /** Puts the end dot on the last value of the line, while that lies in the window. */
    const setEnd = (self: uPlot): void => {
      const ys = (self.data[lineIdx] ?? []) as ArrayLike<number | null>;
      let index = ys.length - 1;
      while (index >= 0 && (ys[index] ?? null) === null) index -= 1;
      const x = (self.data[0] as ArrayLike<number>)[index] ?? Number.NaN;
      end.hidden = lineIdx === 0 || !(x >= (self.scales.x?.min ?? 0) && x <= (self.scales.x?.max ?? 0));
      if (end.hidden) return;
      end.style.transform = `translate(${self.valToPos(x, 'x').toFixed(2)}px, ${self.valToPos(ys[index] ?? 0, 'y').toFixed(2)}px)`;
    };

    /** The read-back is for a spec: four times a second is enough while the picture moves. */
    let published = 0;
    let readings = 0;
    const publish = (self: uPlot): void => {
      const now = performance.now();
      if (mover.current?.moving === true && mover.current.readings === readings && now - published < 250) return;
      published = now;
      readings = mover.current?.readings ?? 0;
      publishView(element, self, live.current.series.map((entry) => entry.kind));
    };

    const opts = {
      width: Math.max(1, Math.round(rect.width)),
      height: Math.max(MIN_HEIGHT, Math.round(rect.height)),
      // Room for half a label above the top tick and below the zero line; the axis is at the right edge.
      padding: [8, 0, 8, 0],
      legend: { show: false },
      title: '',
      scales: { x: { time: true }, y: { time: false, range: fit } },
      series: [
        { label: '' },
        ...colors.map((_, index): uPlot.Series => {
          const seriesIdx = index + 1;
          const kind = live.current.series[index]?.kind ?? 'line';
          return {
            label: live.current.series[index]?.label ?? '',
            show: true,
            spanGaps: false,
            stroke: kind === 'bars' ? undefined : () => token(colorVar(seriesIdx)),
            fill:
              kind === 'bars'
                ? () => token(colorVar(seriesIdx))
                : kind === 'line'
                  ? (self: uPlot): CanvasGradient | string => {
                      const top = self.bbox.top;
                      const gradient = self.ctx.createLinearGradient(0, top, 0, top + self.bbox.height);
                      gradient.addColorStop(0, withAlpha(token(colorVar(seriesIdx)), Number(token('--ib-chart-wash') || '0.16')));
                      gradient.addColorStop(1, withAlpha(token(colorVar(seriesIdx)), 0));
                      return gradient;
                    }
                  : undefined,
            width: kind === 'line' ? 2 : 1,
            cap: 'round',
            // Whole pixels would make a gliding line and its bars tremble.
            pxAlign: 0,
            paths: kind === 'points' ? () => null : kind === 'bars' ? uPlot.paths.bars?.({ size: [0.7, MAX_BAR_WIDTH, 1] }) : uPlot.paths.spline?.(),
            points: { show: kind === 'points', size: 3, width: 0, stroke: () => token('--ib-fg-3'), fill: () => token('--ib-fg-3') },
          };
        }),
      ],
      axes: [
        { show: false },
        {
          scale: 'y',
          // The right edge: uPlot's `Side.Right`, an ambient const enum that the build cannot inline.
          // eslint-disable-next-line @typescript-eslint/no-unsafe-enum-assignment -- why: `Side` is `declare const enum` in uPlot's typings, so its value is written as the number it stands for (1).
          side: 1,
          size: AXIS_WIDTH,
          gap: 6,
          splits: () => axis.ticks.slice(),
          // One label per tick, in the window's number format (German decimal comma): uPlot takes
          // the returned strings one per tick and draws each as it is.
          values: (_self: uPlot, splits: number[]): string[] => {
            const decimals = tickDecimals(splits);
            return splits.map((tick) => live.current.formatTick(tick, decimals));
          },
          grid: { show: true, width: 1, stroke: () => token('--ib-line') },
          border: { show: false },
          ticks: { show: true, size: 4, width: 1, stroke: () => token('--ib-line') },
          font: FONT,
          stroke: () => token('--ib-fg-3'),
        },
      ],
      cursor: {
        // The cursor moves on every chart of the group; a drag starts and ends on the chart it is made on.
        sync: {
          key: syncKey,
          setSeries: false,
          filters: { pub: () => true, sub: (type: string) => type !== 'mousedown' && type !== 'mouseup' },
        },
        drag: { x: zoomable, y: false, setScale: false, dist: 8 },
        bind: {
          // uPlot draws the drag band and keeps it in `self.select`; at mouseup the span under the
          // band becomes the page's zoom, and the band is cleared (the scale change redraws the plot).
          mouseup: (self: uPlot, _targ: HTMLElement, handler: uPlot.Cursor.MouseListener) => {
            return (event: MouseEvent) => {
              handler(event);
              const sel = self.select;
              if (sel.width >= 2) {
                const a = self.posToVal(sel.left, 'x') * 1000;
                const b = self.posToVal(sel.left + sel.width, 'x') * 1000;
                const selection = selectZoom(a, b, live.current.fromMs, live.current.toMs);
                if (selection !== null) live.current.onZoom(selection);
              }
              self.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
              return null;
            };
          },
        },
        // The crosshair is a vertical hairline (time-chart.css gives it the token colour), no horizontal one.
        x: true,
        y: false,
        points: { show: false },
      },
      hooks: {
        // The shared cursor shows and moves the tooltip: one moment, every chart of the group.
        setCursor: [(self: uPlot) => { setTip(self); }],
        // What the canvas drew, for a spec: the y ceiling and what the visible window holds.
        draw: [setEnd, publish],
      },
    } as uPlot.Options;

    const instance = new uPlot(opts, [[]], element);
    chart.current = instance;
    instance.over.append(end, dot, tooltip);
    const draw = new LiveDraw(instance);
    mover.current = draw;
    draw.read(latest.current);

    const resize = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry === undefined || entry.contentRect.width < 1 || entry.contentRect.height < 1) return;
      instance.setSize({ width: Math.round(entry.contentRect.width), height: Math.max(MIN_HEIGHT, Math.round(entry.contentRect.height)) });
    });
    resize.observe(element);

    const gestures = zoomable ? bindZoomGestures(element, instance, live) : NO_ZOOM;

    const onKey = (event: KeyboardEvent): void => {
      const { zoom: open, fromMs: dataFrom, toMs: dataTo, onZoom } = live.current;
      if (event.key === 'Escape') {
        onZoom(null);
        return;
      }
      if (event.key === '-') {
        // The keyboard's way out, beside the toolbar's ⊖: one step back, the span doubled.
        event.preventDefault();
        onZoom(zoomOut(open, dataFrom, dataTo));
        return;
      }
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
      event.preventDefault();
      if (event.shiftKey && open !== null) {
        // Shift + an arrow moves the window half a span; a plain arrow moves the cursor one sample.
        const step = panStepMs(open, dataFrom, dataTo);
        onZoom(panZoom(open, (event.key === 'ArrowRight' ? 1 : -1) * step, dataFrom, dataTo));
        return;
      }
      const index = instance.cursor.idx ?? 0;
      const xs = instance.data[0] as ArrayLike<number>;
      const next = Math.min(xs.length - 1, Math.max(0, index + (event.key === 'ArrowRight' ? 1 : -1)));
      instance.setCursor({ left: instance.valToPos(xs[next] ?? 0, 'x'), top: 0 });
    };
    const onDoubleClick = (): void => {
      live.current.onZoom(null);
    };
    element.addEventListener('keydown', onKey);
    element.addEventListener('dblclick', onDoubleClick);

    const redraw = (): void => {
      token.forget();
      instance.redraw(true);
    };
    const theme = new MutationObserver(redraw);
    theme.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'data-contrast'] });
    const scheme = window.matchMedia('(prefers-color-scheme: light)');
    scheme.addEventListener('change', redraw);

    return () => {
      resize.disconnect();
      theme.disconnect();
      scheme.removeEventListener('change', redraw);
      gestures();
      draw.dispose();
      mover.current = null;
      element.removeEventListener('keydown', onKey);
      element.removeEventListener('dblclick', onDoubleClick);
      instance.destroy();
      chart.current = null;
    };
    // `shape` names what the options are built from; data, zoom and props move the live chart.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shape, view, zoomable]);

  // Data and zoom move the chart that stands.
  useEffect(() => {
    mover.current?.read(reading);
  }, [reading]);

  // A zoom (or its reset) ends every drag of the group: the band a drag drew, here or on the chart
  // that shares the cursor, goes away with it.
  useEffect(() => {
    chart.current?.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
  }, [zoom]);

  // The toolbar's three ways out of a zoom, all of them the page's own zoom, so every chart of the
  // group moves with them: half a span along time, one step back (the span doubled), and the reset.
  const panBy = (direction: number): void => {
    if (zoom === null) return;
    onZoom(panZoom(zoom, direction * panStepMs(zoom, fromMs, toMs), fromMs, toMs));
  };
  const zoomOutStep = (): void => {
    onZoom(zoomOut(zoom, fromMs, toMs));
  };
  const resetZoom = (): void => {
    onZoom(null);
  };

  return (
    <div className={cn('group/chart flex min-h-0 flex-1 flex-col', className)}>
      {view === 'table' ? (
        <div className="grid content-start gap-2">
          <ChartTable series={series.map((entry) => ({ id: entry.id, label: entry.label, values: entry.values }))} table={table} formatValue={formatValue} />
          <Button
            variant="ghost"
            size="sm"
            icon={ChartLine}
            onClick={() => {
              setView('chart');
            }}
            className="justify-self-end"
          >
            {table.showChart}
          </Button>
        </div>
      ) : (
        <>
          {/* The way out where the eye is: the chart's own toolbar, in the card's top-right corner
              above the plot (over no data) — the span it shows, and ‹ ⊖ › ✕ for one step back,
              one step out, and the reset — with the quiet word beside it on how to move the window. */}
          {zooming === undefined || zoom === null ? null : (
            <div className="ib-zoom-bar" data-zoom-toolbar role="group" aria-label={zooming.controls}>
              <span className="ib-zoom-span" data-zoom-bar-span>
                {zooming.span}
              </span>
              <span className="ib-zoom-hint">{zooming.panHint}</span>
              <IconButton icon={ChevronLeft} label={zooming.panLeftLabel} dense small onClick={() => { panBy(-1); }} />
              <IconButton icon={ZoomOut} label={zooming.zoomOutLabel} dense small onClick={zoomOutStep} />
              <IconButton icon={ChevronRight} label={zooming.panRightLabel} dense small onClick={() => { panBy(1); }} />
              <IconButton icon={X} label={zooming.resetLabel} dense small onClick={resetZoom} />
            </div>
          )}
          <div className="relative flex min-h-0 flex-1 flex-col">
            {/* The chart is a labelled image the keyboard drives: arrows move the cursor one sample,
                Shift + arrows move the window, "-" zooms out and Esc resets the zoom. The focusable
                frame is the host uPlot draws into. */}
            {/* eslint-disable jsx-a11y/no-noninteractive-tabindex -- why: keyboard access to the chart is the task's a11y requirement; the labelled image role sits on the child. */}
            <div
              ref={host}
              tabIndex={0}
              data-chart-id={testId}
              data-running={head === null ? undefined : ''}
              data-x-from={String(zoom?.fromMs ?? fromMs)}
              data-x-to={String(zoom?.toMs ?? toMs)}
              className="ib-uplot-host min-h-[180px] flex-1"
            >
              <span role="img" aria-label={summary} className="pointer-events-none absolute inset-0" />
            </div>
            {/* eslint-enable jsx-a11y/no-noninteractive-tabindex */}
            {!hasData ? <InlineEmpty className="absolute inset-[0_44px_0_0] px-4">{empty}</InlineEmpty> : null}
            {hasData && !inView ? (
              <div data-chart-empty className="pointer-events-none absolute inset-[0_44px_0_0] grid px-4">
                <InlineEmpty>{noData}</InlineEmpty>
              </div>
            ) : null}
            <div className="ib-chart-ends">
              <span>{startLabel}</span>
              <span>{endLabel}</span>
            </div>
          </div>
        </>
      )}
      {/* The key under the chart, with the table toggle at its right end: it names the series, and the
          toggle never sits over the chart's own labels. Under the key, the hint a reader sees before
          the first zoom: how to open one, how to zoom with the wheel, and how it is taken back. It
          keeps its line, so the card does not jump when the pointer comes. */}
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          {legend}
          {zooming !== undefined && zoom === null ? (
            <div
              data-chart-hint
              className="ib-chart-hint opacity-0 transition-opacity duration-(--ib-duration-fast) group-hover/chart:opacity-100 group-focus-within/chart:opacity-100"
            >
              {zooming.zoomHint}
            </div>
          ) : null}
        </div>
        {hasData && view === 'chart' ? (
          <IconButton
            icon={Table2}
            label={table.showTable}
            pressed={false}
            dense
            small
            onClick={() => {
              setView('table');
            }}
            className="mt-1.5 opacity-0 transition-opacity duration-(--ib-duration-fast) group-focus-within/chart:opacity-100 group-hover/chart:opacity-100 focus-visible:opacity-100"
          />
        ) : null}
      </div>
    </div>
  );
}
