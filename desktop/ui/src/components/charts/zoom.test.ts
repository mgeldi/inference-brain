import { describe, expect, it } from 'vitest';

import {
  clampZoom,
  MIN_ZOOM_MS,
  PAN_HALF,
  panStepMs,
  panZoom,
  selectZoom,
  WHEEL_NOTCH_PX,
  ZOOM_STEP,
  zoomBy,
  zoomFactor,
  zoomOut,
  zoomSpanMs,
  type ZoomWindow,
} from './zoom';

const HOUR_MS = 60 * 60_000;
const DAY_START = new Date(2026, 10, 3, 14, 0, 0).getTime();

describe('zoom_state_of_the_activity_charts', () => {
  it('a drag over 14:05 to 14:20 is that window, in the order it was dragged', () => {
    const from = DAY_START + 5 * 60_000;
    const to = DAY_START + 20 * 60_000;
    expect(selectZoom(from, to, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: from, toMs: to });
    expect(selectZoom(to, from, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: from, toMs: to });
  });

  it('a drag is clamped into the data', () => {
    const data = { from: DAY_START, to: DAY_START + HOUR_MS };
    const zoom = selectZoom(DAY_START - 60_000, DAY_START + 10 * 60_000, data.from, data.to);
    expect(zoom).toEqual({ fromMs: data.from, toMs: DAY_START + 10 * 60_000 });
  });

  it('a click (a drag shorter than the minimum) selects nothing: the zoom stays as it is', () => {
    const mid = DAY_START + 30 * 60_000;
    expect(selectZoom(mid, mid + MIN_ZOOM_MS - 1000, DAY_START, DAY_START + HOUR_MS)).toBeNull();
    expect(selectZoom(mid, mid, DAY_START, DAY_START + HOUR_MS)).toBeNull();
  });

  it('a selection over the whole window is a reset, not a zoom', () => {
    expect(selectZoom(DAY_START, DAY_START + HOUR_MS, DAY_START, DAY_START + HOUR_MS)).toBeNull();
    expect(selectZoom(DAY_START - 60_000, DAY_START + HOUR_MS + 60_000, DAY_START, DAY_START + HOUR_MS)).toBeNull();
  });

  it('a zoom is reset by picking it away (null), and a preset range means null', () => {
    const zoom: ZoomWindow | null = { fromMs: DAY_START + 60_000, toMs: DAY_START + 15 * 60_000 };
    expect(clampZoom(zoom, DAY_START, DAY_START + HOUR_MS)).toEqual(zoom);
    expect(clampZoom(null, DAY_START, DAY_START + HOUR_MS)).toBeNull();
  });

  it('a window the samples slid past is moved back onto the data, and one that no longer fits is a reset', () => {
    const zoom = { fromMs: DAY_START, toMs: DAY_START + 10 * 60_000 };
    // The data slid 5 min on: the window keeps its 5 min, moved on.
    expect(clampZoom(zoom, DAY_START + 5 * 60_000, DAY_START + 65 * 60_000)).toEqual({
      fromMs: DAY_START + 5 * 60_000,
      toMs: DAY_START + 10 * 60_000,
    });
    // The data is entirely past the window: no zoom.
    expect(clampZoom(zoom, DAY_START + 30 * 60_000, DAY_START + 90 * 60_000)).toBeNull();
  });

  it('the span of the zoom is the window, and of no zoom the full data', () => {
    const zoom = { fromMs: DAY_START + 60_000, toMs: DAY_START + 15 * 60_000 };
    expect(zoomSpanMs(zoom, DAY_START, DAY_START + HOUR_MS)).toBe(14 * 60_000);
    expect(zoomSpanMs(null, DAY_START, DAY_START + HOUR_MS)).toBe(HOUR_MS);
  });
});

describe('zooming_out_with_the_button_in_the_chart', () => {
  it('a zoom out doubles the visible span around its centre', () => {
    const zoom = { fromMs: DAY_START + 20 * 60_000, toMs: DAY_START + 30 * 60_000 };
    // 10 min around 14:25 becomes 20 min around it: 14:15 to 14:35.
    expect(zoomOut(zoom, DAY_START, DAY_START + HOUR_MS)).toEqual({
      fromMs: DAY_START + 15 * 60_000,
      toMs: DAY_START + 35 * 60_000,
    });
  });

  it('a zoom out is clamped at both ends: the doubled span stays, the window slides onto the data', () => {
    // 14:02 to 14:12 doubled would start at 13:57: it starts at 14:00 and keeps its 20 min.
    const nearLeft = { fromMs: DAY_START + 2 * 60_000, toMs: DAY_START + 12 * 60_000 };
    expect(zoomOut(nearLeft, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: DAY_START, toMs: DAY_START + 20 * 60_000 });
    // 14:50 to 14:58 doubled is 16 min, which ends past 15:00: it ends there and starts at 14:44.
    const nearRight = { fromMs: DAY_START + 50 * 60_000, toMs: DAY_START + 58 * 60_000 };
    expect(zoomOut(nearRight, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: DAY_START + 44 * 60_000, toMs: DAY_START + HOUR_MS });
  });

  it('a zoom out that reaches the full range ends the zoom, and one from no zoom is nothing', () => {
    expect(zoomOut(null, DAY_START, DAY_START + HOUR_MS)).toBeNull();
    // 40 min doubled is 80, wider than the hour: what is left is the hour, which is no zoom.
    expect(zoomOut({ fromMs: DAY_START + 10 * 60_000, toMs: DAY_START + 50 * 60_000 }, DAY_START, DAY_START + HOUR_MS)).toBeNull();
    // Exactly the full range doubled ends it too.
    expect(zoomOut({ fromMs: DAY_START, toMs: DAY_START + 30 * 60_000 }, DAY_START, DAY_START + HOUR_MS)).toBeNull();
  });

  it('the minus key and the button do the same thing: one step is one doubling', () => {
    const zoom = { fromMs: DAY_START + 25 * 60_000, toMs: DAY_START + 35 * 60_000 };
    expect(zoomOut(zoom, DAY_START, DAY_START + HOUR_MS)).toEqual(zoomBy(zoom, DAY_START + 30 * 60_000, ZOOM_STEP, DAY_START, DAY_START + HOUR_MS));
    expect(ZOOM_STEP).toBe(2);
  });
});

describe('moving_the_window_along_time', () => {
  it('one step is half the visible span, and one press moves the window by exactly that', () => {
    const zoom = { fromMs: DAY_START + 10 * 60_000, toMs: DAY_START + 30 * 60_000 };
    const step = panStepMs(zoom, DAY_START, DAY_START + HOUR_MS);
    expect(step).toBe(PAN_HALF * (zoom.toMs - zoom.fromMs));
    expect(panZoom(zoom, step, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: DAY_START + 20 * 60_000, toMs: DAY_START + 40 * 60_000 });
    expect(panZoom(zoom, -step, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: DAY_START, toMs: DAY_START + 20 * 60_000 });
  });

  it('a pan keeps the span and stops at both ends of the data', () => {
    const zoom = { fromMs: DAY_START + 60_000, toMs: DAY_START + 11 * 60_000 };
    expect(panZoom(zoom, -10 * 60_000, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: DAY_START, toMs: DAY_START + 10 * 60_000 });
    expect(panZoom(zoom, 60 * 60_000, DAY_START, DAY_START + HOUR_MS)).toEqual({ fromMs: DAY_START + 50 * 60_000, toMs: DAY_START + HOUR_MS });
    // Already at the left end: a pan left leaves it there, same window.
    expect(panZoom({ fromMs: DAY_START, toMs: DAY_START + 10 * 60_000 }, -60_000, DAY_START, DAY_START + HOUR_MS)).toEqual({
      fromMs: DAY_START,
      toMs: DAY_START + 10 * 60_000,
    });
  });

  it('nothing moves while the whole window is shown, and a window as wide as the data has nothing to move', () => {
    expect(panZoom(null, 60_000, DAY_START, DAY_START + HOUR_MS)).toBeNull();
    expect(panZoom({ fromMs: DAY_START, toMs: DAY_START + HOUR_MS }, 60_000, DAY_START, DAY_START + HOUR_MS)).toBeNull();
    expect(panStepMs(null, DAY_START, DAY_START + HOUR_MS)).toBe(0);
  });
});

describe('the wheel over a chart (Strg + Mausrad and a pinch)', () => {
  it('zooming in halves the span and keeps the pointer at the same place on the screen', () => {
    const zoom = { fromMs: DAY_START + 20 * 60_000, toMs: DAY_START + 40 * 60_000 };
    const at = DAY_START + 35 * 60_000; // three quarters across
    const opened = zoomBy(zoom, at, 1 / ZOOM_STEP, DAY_START, DAY_START + HOUR_MS);
    expect(opened).not.toBeNull();
    const span = (opened?.toMs ?? 0) - (opened?.fromMs ?? 0);
    expect(span).toBe(10 * 60_000);
    expect((at - (opened?.fromMs ?? 0)) / span).toBeCloseTo(0.75, 9);
    expect(zoomSpanMs(opened, DAY_START, DAY_START + HOUR_MS)).toBe(10 * 60_000);
  });

  it('zooming in on the whole window opens a window around the pointer, and the pointer is at the middle of it', () => {
    expect(zoomBy(null, DAY_START + 30 * 60_000, 1 / ZOOM_STEP, DAY_START, DAY_START + HOUR_MS)).toEqual({
      fromMs: DAY_START + 15 * 60_000,
      toMs: DAY_START + 45 * 60_000,
    });
  });

  it('zooming out doubles the span around the pointer, clamped into the data, and ends at the full range', () => {
    const zoom = { fromMs: DAY_START + 20 * 60_000, toMs: DAY_START + 30 * 60_000 };
    // 14:28 is four fifths across the 10 min; doubled to 20 min, it stays four fifths across.
    expect(zoomBy(zoom, DAY_START + 28 * 60_000, ZOOM_STEP, DAY_START, DAY_START + HOUR_MS)).toEqual({
      fromMs: DAY_START + 12 * 60_000,
      toMs: DAY_START + 32 * 60_000,
    });
    // A window of half the data doubled is the whole data: no zoom.
    expect(zoomBy({ fromMs: DAY_START + 10 * 60_000, toMs: DAY_START + 40 * 60_000 }, DAY_START + 25 * 60_000, ZOOM_STEP, DAY_START, DAY_START + HOUR_MS)).toBeNull();
    expect(zoomBy(null, DAY_START + 30 * 60_000, ZOOM_STEP, DAY_START, DAY_START + HOUR_MS)).toBeNull();
  });

  it('a wheel in never goes below the shortest window, and the shortest window is what a drag needs', () => {
    const tiny = { fromMs: DAY_START + 30 * 60_000, toMs: DAY_START + 30 * 60_000 + 2 * MIN_ZOOM_MS };
    const tighter = zoomBy(tiny, DAY_START + 31 * 60_000, 1 / ZOOM_STEP, DAY_START, DAY_START + HOUR_MS);
    expect((tighter?.toMs ?? 0) - (tighter?.fromMs ?? 0)).toBe(MIN_ZOOM_MS);
    expect(zoomSpanMs(tighter, DAY_START, DAY_START + HOUR_MS)).toBe(MIN_ZOOM_MS);
  });

  it('a window that has been moved keeps its span when the wheel zooms it, so the two ways of moving agree', () => {
    const zoom = { fromMs: DAY_START + 10 * 60_000, toMs: DAY_START + 30 * 60_000 };
    const moved = panZoom(zoom, panStepMs(zoom, DAY_START, DAY_START + HOUR_MS), DAY_START, DAY_START + HOUR_MS);
    expect(moved).toEqual({ fromMs: DAY_START + 20 * 60_000, toMs: DAY_START + 40 * 60_000 });
    expect(zoomSpanMs(moved, DAY_START, DAY_START + HOUR_MS)).toBe(zoomSpanMs(zoom, DAY_START, DAY_START + HOUR_MS));
  });

  it('one notch of the wheel is one step, and a trackpad pinch is a smaller one of the same kind', () => {
    expect(zoomFactor(0)).toBe(1);
    expect(zoomFactor(WHEEL_NOTCH_PX)).toBeCloseTo(ZOOM_STEP, 9);
    expect(zoomFactor(-WHEEL_NOTCH_PX)).toBeCloseTo(1 / ZOOM_STEP, 9);
    // A pinch of a tenth of a notch: a small factor, so the window follows the fingers.
    const pinch = zoomFactor(-WHEEL_NOTCH_PX / 10);
    expect(pinch).toBeLessThan(1);
    expect(pinch).toBeGreaterThan(1 / ZOOM_STEP);
  });

  it('a wheel out widens a panned window where it stands, with the pointer kept in the middle', () => {
    const zoom = { fromMs: DAY_START + 30 * 60_000, toMs: DAY_START + 40 * 60_000 };
    const panned = panZoom(zoom, panStepMs(zoom, DAY_START, DAY_START + HOUR_MS), DAY_START, DAY_START + HOUR_MS);
    expect(panned).toEqual({ fromMs: DAY_START + 35 * 60_000, toMs: DAY_START + 45 * 60_000 });
    expect(zoomBy(panned, DAY_START + 40 * 60_000, ZOOM_STEP, DAY_START, DAY_START + HOUR_MS)).toEqual({
      fromMs: DAY_START + 30 * 60_000,
      toMs: DAY_START + 50 * 60_000,
    });
  });
});
