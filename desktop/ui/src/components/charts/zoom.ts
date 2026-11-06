// The zoom of the Activity time charts: one window in time that every chart of the page shares. A
// drag across a chart selects a span; the chart's own toolbar, Ctrl + wheel, the minus key, a preset
// range or a reset takes it away; and the window moves: a pan (the toolbar's arrows, Shift + drag,
// Shift + wheel, a sideways swipe, Shift + an arrow) slides it along the data, and the window follows
// the data: a zoom the samples have slid past is clamped back onto them. Pure, so that a test can pin
// select, zoom out, pan, wheel, reset and clamping. Start at `selectZoom`, then `zoomOut` and `panZoom`.

export const SECOND_MS = 1000;
export const MINUTE_MS = 60 * SECOND_MS;
export const HOUR_MS = 60 * MINUTE_MS;

/** A drag of less than this is a click, not a zoom. It is also the shortest window a zoom-in opens. */
export const MIN_ZOOM_MS = 15 * SECOND_MS;

/** One zoom step, wheel or button: out doubles the visible span, in halves it. */
export const ZOOM_STEP = 2;

/** The wheel delta of one notch, whose span factor is `ZOOM_STEP`. */
export const WHEEL_NOTCH_PX = 100;

/** One press of a pan button, and Shift + an arrow, moves the window by half of what it shows. */
export const PAN_HALF = 0.5;

/** The window a reader has dragged open, in absolute times. */
export interface ZoomWindow {
  readonly fromMs: number;
  readonly toMs: number;
}

/**
 * The window of a drag from `aMs` to `bMs` over data that spans `dataFromMs` to `dataToMs`: the two
 * ends in order, clamped into the data. `null` when the selection is a click (shorter than
 * `MIN_ZOOM_MS`) or the whole window (a drag over all of it is a reset).
 */
export function selectZoom(aMs: number, bMs: number, dataFromMs: number, dataToMs: number): ZoomWindow | null {
  const from = Math.min(aMs, bMs);
  const to = Math.max(aMs, bMs);
  const clamped = clampZoom({ fromMs: from, toMs: to }, dataFromMs, dataToMs);
  if (clamped === null) return null;
  if (clamped.toMs - clamped.fromMs < MIN_ZOOM_MS) return null;
  // A selection over the whole window (one second of pointer slack) is a zoom out.
  if (clamped.fromMs <= dataFromMs + 1000 && clamped.toMs >= dataToMs - 1000) return null;
  return clamped;
}

/**
 * `zoom` kept inside the data span: a window the samples slid past moves onto them, a window that
 * only touches them is a reset.
 */
export function clampZoom(zoom: ZoomWindow | null, dataFromMs: number, dataToMs: number): ZoomWindow | null {
  if (zoom === null) return null;
  const from = Math.max(zoom.fromMs, dataFromMs);
  const to = Math.min(zoom.toMs, dataToMs);
  if (to - from < MIN_ZOOM_MS) return null;
  return { fromMs: from, toMs: to };
}

/** The span of a zoom over the full data: `null` stays the whole window. */
export function zoomSpanMs(zoom: ZoomWindow | null, dataFromMs: number, dataToMs: number): number {
  if (zoom === null) return Math.max(0, dataToMs - dataFromMs);
  return Math.max(0, zoom.toMs - zoom.fromMs);
}

/** Where `atMs` lies in a window, as the share of its width it is seen at (clamped into the window). */
function shareOf(atMs: number, fromMs: number, toMs: number): number {
  const span = toMs - fromMs;
  if (span <= 0) return 0.5;
  return Math.min(1, Math.max(0, (atMs - fromMs) / span));
}

/**
 * The window that shows `spanMs` of time and keeps the moment `atMs` at the share of its width it had
 * in `zoom`, slid inside the data. `null` when `spanMs` is the whole window: the full range is not a
 * zoom, so a window that reaches it ends the zoom.
 */
function resizeZoom(zoom: ZoomWindow, atMs: number, spanMs: number, dataFromMs: number, dataToMs: number): ZoomWindow | null {
  const full = dataToMs - dataFromMs;
  if (full <= 0 || spanMs >= full) return null;
  let from = atMs - shareOf(atMs, zoom.fromMs, zoom.toMs) * spanMs;
  if (from < dataFromMs) from = dataFromMs;
  if (from > dataToMs - spanMs) from = dataToMs - spanMs;
  return { fromMs: from, toMs: from + spanMs };
}

/**
 * The wheel over a chart, and a pinch on a touchpad (which arrives as a Ctrl + wheel): the window of
 * `zoom` with its span multiplied by `factor` (`> 1` widens it, `< 1` narrows it) around the moment
 * `atMs` — the pointer's time, so what is under the pointer stays under it — and clamped into the
 * data. Narrowing the whole window opens one; widening it is `null`, nothing is wider than all of it,
 * and a window that reaches the full range is `null`: at the full range the zoom ends. A narrowed
 * window is never shorter than `MIN_ZOOM_MS`.
 */
export function zoomBy(zoom: ZoomWindow | null, atMs: number, factor: number, dataFromMs: number, dataToMs: number): ZoomWindow | null {
  if (zoom === null && factor >= 1) return null;
  const base = zoom ?? { fromMs: dataFromMs, toMs: dataToMs };
  const next = Math.max(MIN_ZOOM_MS, (base.toMs - base.fromMs) * factor);
  return resizeZoom(base, atMs, next, dataFromMs, dataToMs);
}

/**
 * The span factor of a wheel or pinch delta: one notch (`WHEEL_NOTCH_PX` of scrolling) is
 * `ZOOM_STEP`, a trackpad's small steps a proportionally small factor, so a pinch grows and shrinks
 * the window as the fingers do.
 */
export function zoomFactor(deltaPx: number): number {
  return Math.exp((deltaPx * Math.LN2) / WHEEL_NOTCH_PX);
}

/**
 * One step out: the visible span doubled around its own centre — the chart toolbar's "Zoom out"
 * button, the minus key. `null` when the reader is at the full range already: that is where the zoom
 * ends.
 */
export function zoomOut(zoom: ZoomWindow | null, dataFromMs: number, dataToMs: number): ZoomWindow | null {
  if (zoom === null) return null;
  return zoomBy(zoom, (zoom.fromMs + zoom.toMs) / 2, ZOOM_STEP, dataFromMs, dataToMs);
}

/**
 * How far one press of a pan button, and Shift + an arrow, moves the window: half of what it shows.
 * `0` with no zoom, where there is nothing to move.
 */
export function panStepMs(zoom: ZoomWindow | null, dataFromMs: number, dataToMs: number): number {
  if (zoom === null) return 0;
  return Math.min((zoom.toMs - zoom.fromMs) * PAN_HALF, Math.max(0, dataToMs - dataFromMs));
}

/**
 * The window `byMs` further along time (`> 0` shows later), its span unchanged and its ends kept on
 * the data: at an end it stays there, so a pan cannot run off. `null` in, `null` out — the whole
 * window is not moved — and so is a window as wide as the data.
 */
export function panZoom(zoom: ZoomWindow | null, byMs: number, dataFromMs: number, dataToMs: number): ZoomWindow | null {
  if (zoom === null) return null;
  const full = dataToMs - dataFromMs;
  const span = Math.min(zoom.toMs - zoom.fromMs, full);
  if (span <= 0 || span >= full) return null;
  const from = Math.min(Math.max(zoom.fromMs + byMs, dataFromMs), dataToMs - span);
  return { fromMs: from, toMs: from + span };
}
