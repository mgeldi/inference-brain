// The hand that moves a uPlot chart. It holds what is drawn apart from what was read: new values are
// gone over to in half a second, the y axis eases to a new ceiling, and the window of a chart that
// ends "now" slides with the clock. It draws only when something moved by a visible step, at most
// some thirty times a second, and not at all while the window is hidden. A person who wants no motion
// gets every reading at once. The arithmetic is `glide.ts`; `TimeChart.tsx` owns the chart.
import type uPlot from 'uplot';

import { isWindowHidden, WINDOW_ATTRIBUTE } from '../../lib/windowState';
import { BLEND_MS, easeOut, holdAtEdge, JOIN_MS, mix, startOf, stepMs, windowAt, type Row, type RowKind } from './glide';
import type { ZoomWindow } from './zoom';

/** The least time between two drawings of a blend: 30 a second look smooth and cost half of 60. */
const FRAME_MS = 30;

export interface Reading {
  /** The moments in seconds, oldest first. */
  readonly xs: readonly number[];
  readonly rows: readonly Row[];
  readonly kinds: readonly RowKind[];
  /** The value of an answer that runs now, drawn at the right edge of the line rows; `null` when none runs. */
  readonly head: number | null;
  /** The length of a window that ends now; `null` for a chart of a fixed span. */
  readonly spanMs: number | null;
  /** The fixed window: a zoom, or the span of the data. `null` lets the window follow the clock. */
  readonly fixed: ZoomWindow | null;
}

/** Whether the person (or the desktop) asked for no motion. */
function still(): boolean {
  return document.documentElement.getAttribute('data-motion') === 'reduce' || window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** Whether two readings draw the same picture: a poll that found nothing new moves nothing. */
function same(left: Reading, right: Reading): boolean {
  const equal = (a: Row, b: Row): boolean => a === b || (a.length === b.length && a.every((value, index) => value === b[index]));
  return (
    left.head === right.head &&
    left.spanMs === right.spanMs &&
    left.fixed === right.fixed &&
    equal(left.xs as Row, right.xs as Row) &&
    left.rows.length === right.rows.length &&
    left.rows.every((row, index) => equal(row, right.rows[index] ?? []))
  );
}

export class LiveDraw {
  private reading: Reading | null = null;
  private xs: number[] = [];
  private from: Row[] = [];
  /** The rows the drawing goes to: the reading's own, with the running answer at the end. */
  private target: Row[] = [];
  private shown: Row[] = [];
  private blendAt: number | null = null;
  private axis = { from: 0, to: 0, at: 0 };
  private frame = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private lastDraw = 0;
  /** Counts the readings drawn, so a reader of the picture knows a new one. */
  readings = 0;
  private readonly watcher: MutationObserver;

  constructor(private readonly chart: uPlot) {
    this.watcher = new MutationObserver(this.resume);
    this.watcher.observe(document.documentElement, { attributes: true, attributeFilter: [WINDOW_ATTRIBUTE] });
    document.addEventListener('visibilitychange', this.resume);
  }

  /** Whether the next frame will differ from this one: a blend or the axis is under way. */
  get moving(): boolean {
    return this.blendAt !== null || this.axis.from !== this.axis.to;
  }

  /** The window the chart shows now. */
  view(): ZoomWindow {
    const reading = this.reading;
    if (reading === null) return { fromMs: 0, toMs: 1 };
    if (reading.fixed !== null || reading.spanMs === null) return reading.fixed ?? { fromMs: 0, toMs: 1 };
    return windowAt(Date.now(), reading.spanMs);
  }

  /** Takes a new reading; the drawing goes over to it when the same live window stays open. */
  read(next: Reading): void {
    const before = this.reading;
    if (before !== null && same(before, next)) return;
    const flows = before !== null && before.xs.length > 0 && next.fixed === null && before.fixed === null && before.spanMs === next.spanMs && this.free();
    const { head } = next;
    const xs = [...next.xs];
    const target = next.rows.map((row) => (head === null ? row : [...row]));
    if (head !== null) {
      const edge = this.edge(next);
      const last = xs[xs.length - 1] ?? edge;
      // An answer after a pause starts a line of its own.
      if (edge - last > JOIN_MS / 1000) {
        xs.push(last + 0.001);
        for (const row of target) row.push(null);
      }
      xs.push(edge);
      target.forEach((row, index) => row.push(next.kinds[index] === 'line' ? head : null));
    }
    holdAtEdge(xs, next.xs, this.edge(next));
    this.from = target.map((row, index) => (flows ? startOf(next.kinds[index] ?? 'line', this.xs, this.shown[index] ?? [], xs, row) : row));
    this.reading = next;
    this.readings += 1;
    this.target = target;
    this.xs = xs;
    this.shown = this.from.map((row) => [...row]);
    this.blendAt = flows ? performance.now() : null;
    if (!flows) this.axis.from = this.axis.to;
    this.draw();
  }

  /** The value of the running answer the line goes to, so the axis makes room before it is there. */
  get coming(): number {
    return this.reading?.fixed === null ? (this.reading.head ?? 0) : 0;
  }

  /**
   * The ceiling to draw for an axis that should end at `max`: it eases there while the chart is live,
   * and never lies below `drawn`, the highest value that stands already.
   */
  ceiling(max: number, drawn: number): number {
    const now = performance.now();
    const shown = this.eased(now);
    if (max !== this.axis.to) {
      const eases = this.axis.to > 0 && this.blendAt !== null && this.free();
      this.axis = { from: eases ? shown : max, to: max, at: now };
    }
    return Math.max(this.eased(now), drawn);
  }

  /** Stops the loop and lets go of the page. */
  dispose(): void {
    this.stop();
    this.watcher.disconnect();
    document.removeEventListener('visibilitychange', this.resume);
  }

  private readonly resume = (): void => {
    if (this.hidden()) this.stop();
    else this.draw();
  };

  private hidden(): boolean {
    return document.hidden || isWindowHidden();
  }

  /** Whether anything may move at all. */
  private free(): boolean {
    return !this.hidden() && !still();
  }

  private eased(now: number): number {
    const { from, to, at } = this.axis;
    const progress = easeOut((now - at) / BLEND_MS);
    if (progress >= 1) this.axis.from = to;
    return from + (to - from) * progress;
  }

  /** Where the line ends: the right edge of the live window; in a fixed one, no reading is held back. */
  private edge(reading: Reading): number {
    const last = reading.xs[reading.xs.length - 1] ?? 0;
    if (reading.spanMs === null) return last;
    const edge = windowAt(Date.now(), reading.spanMs).toMs / 1000;
    return reading.fixed === null ? edge : Math.max(last, edge);
  }

  private draw(): void {
    const reading = this.reading;
    if (reading === null) return;
    const now = performance.now();
    this.lastDraw = now;
    const blending = this.blendAt !== null;
    const progress = this.blendAt === null ? 1 : easeOut((now - this.blendAt) / BLEND_MS);
    this.target.forEach((row, index) => {
      mix(this.from[index] ?? row, row, progress, this.shown[index] ?? []);
    });
    if (progress >= 1) this.blendAt = null;
    const held = holdAtEdge(this.xs, reading.xs, this.edge(reading));
    const { fromMs, toMs } = this.view();
    this.chart.batch(() => {
      if (blending || held || this.chart.data[0] !== (this.xs as unknown)) {
        this.chart.setData([this.xs, ...this.shown] as uPlot.AlignedData, false);
      }
      this.chart.setScale('x', { min: fromMs / 1000, max: toMs / 1000 });
    });
    this.schedule();
  }

  private schedule(): void {
    this.stop();
    const reading = this.reading;
    if (reading === null || !this.free()) return;
    const glides = reading.fixed === null && reading.spanMs !== null;
    if (!glides && !this.moving) return;
    const wait = this.moving ? FRAME_MS : stepMs(reading.spanMs ?? 1, this.chart.bbox.width);
    const due = this.lastDraw + wait;
    this.timer = setTimeout(() => {
      this.frame = requestAnimationFrame(() => {
        this.draw();
      });
    }, Math.max(0, due - performance.now() - 8));
  }

  private stop(): void {
    clearTimeout(this.timer);
    cancelAnimationFrame(this.frame);
  }
}
