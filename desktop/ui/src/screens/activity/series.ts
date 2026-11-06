// What the speed chart and its figures are made of: the samples of the hour (or of a persisted day)
// laid on an even time grid, so that a stretch with no samples is a gap in the line; the speed
// figures of a range, from the engine's per-request figures where it has them and from those samples
// where it has none; the ranges the data can fill; and the notes for the gaps a GPU lease leaves.
// (The energy card is made from the daemon's ledger, `energyCardModel.ts`: this module does no energy
// arithmetic, and the arithmetic of a per-request figure lives in `../speed/speedMath.ts`.) Pure, so
// that a test can run it over the fixtures. A number that is not reported is `null` and the screen
// says so, never a zero.
import type { TelemetryHistory } from '../../api';
import type { LeaseRecord } from '../../api/activity';
import type { EnergyState } from '../../api/energy';
import type { DecodeSpeed, PromptSpeed, SpeedRequest } from '../speed/speedMath';
import { decodeSpeedOf, promptSpeedOf, requestSeriesOf } from '../speed/speedMath';

export const RANGE_5_MIN_MS = 5 * 60_000;
export const RANGE_1_H_MS = 60 * 60_000;
export const RANGE_24_H_MS = 24 * 60 * 60_000;

export type RangeId = 'm5' | 'h1' | 'd1';

export const RANGE_MS: Readonly<Record<RangeId, number>> = { m5: RANGE_5_MIN_MS, h1: RANGE_1_H_MS, d1: RANGE_24_H_MS };

/** The daemon's samples come every 5 s unless the document says otherwise. */
const DEFAULT_INTERVAL_MS = 5000;

export type Sample = TelemetryHistory['samples'][number];

function spanOf(history: TelemetryHistory | null): number {
  const first = history?.samples[0]?.t_ms;
  const last = history?.samples.at(-1)?.t_ms;
  return first === undefined || last === undefined ? 0 : last - first;
}

/** The ledger has to hold this much before the hour and the day are offered over it. */
const LEDGER_MIN_MS = 10 * 60_000;

/**
 * The ranges the data can fill. 5 min is always there. The hour is offered once more than ten
 * minutes of the speed ring exist, or once the energy ledger holds ten minutes; 24 h only when the
 * daemon gave a persisted speed history that has samples, or when the ledger holds ten minutes (the
 * energy card then fills it, and the speed card says it keeps one hour).
 */
export function availableRanges(
  hour: TelemetryHistory | null,
  day: TelemetryHistory | null,
  energy: EnergyState | null = null,
  nowMs = 0,
): readonly RangeId[] {
  const since = energy?.recorded_since_ms ?? null;
  const ledger = since !== null && nowMs - since >= LEDGER_MIN_MS;
  const ranges: RangeId[] = ['m5'];
  if (ledger || (hour !== null && hour.samples.length >= 2 && spanOf(hour) > 2 * RANGE_5_MIN_MS)) ranges.push('h1');
  if (ledger || (day !== null && day.samples.length >= 2)) ranges.push('d1');
  return ranges;
}

/** The range the page opens on: the hour when the data has one, else five minutes. */
export function defaultRange(ranges: readonly RangeId[]): RangeId {
  return ranges.includes('h1') ? 'h1' : 'm5';
}

/** The samples laid on a grid of `count` slots that ends at `endMs`; a slot with no sample is `null`. */
export interface Grid {
  readonly count: number;
  readonly intervalMs: number;
  /** The time of the last slot. */
  readonly endMs: number;
  /** The time of each slot. */
  readonly times: readonly number[];
  /** Decode speed; an idle sample (nothing decoded) is a gap, never a zero. */
  readonly decode: readonly (number | null)[];
  readonly prompt: readonly (number | null)[];
}

const reported = (value: number | null): number | null => (value !== null && Number.isFinite(value) && value > 0 ? value : null);

/**
 * How many intervals the newest sample may lie behind "now" before the grid leaves room for the
 * silence after it. A reader that asks every 5 s sees the newest sample between 0 and 10 s old on
 * an ordinary tick; a sample 15 s old or more means the daemon has stopped sampling (a lease).
 */
const TRAILING_INTERVALS = 3;

/**
 * Lays `history` on a grid of `rangeMs`. The grid is anchored on the newest sample, not on the
 * clock, so that the jitter of the daemon's sample times cannot move a sample into a neighbour's
 * slot. When the newest sample is long behind `nowMs` the grid runs on to `nowMs`, and the slots
 * after the newest sample are the gap a lease that is still going leaves.
 */
export function gridOf(history: TelemetryHistory | null, rangeMs: number, nowMs: number): Grid {
  const interval = history !== null && history.interval_ms > 0 ? history.interval_ms : DEFAULT_INTERVAL_MS;
  const count = Math.max(2, Math.round(rangeMs / interval));
  const newest = history?.samples.at(-1)?.t_ms ?? null;
  const lag = newest === null ? 0 : Math.max(0, nowMs - newest);
  const shift = lag > TRAILING_INTERVALS * interval ? Math.round(lag / interval) : 0;
  const endMs = newest === null ? nowMs : newest + shift * interval;
  const decode: (number | null)[] = new Array<number | null>(count).fill(null);
  const prompt: (number | null)[] = new Array<number | null>(count).fill(null);
  for (const sample of history?.samples ?? []) {
    const slot = count - 1 - shift - Math.round(((newest ?? sample.t_ms) - sample.t_ms) / interval);
    if (slot < 0 || slot >= count) continue;
    decode[slot] = reported(sample.decode_tps);
    prompt[slot] = reported(sample.prompt_tps);
  }
  const times = Array.from({ length: count }, (_, slot) => endMs - (count - 1 - slot) * interval);
  return { count, intervalMs: interval, endMs, times, decode, prompt };
}

function mean(values: readonly number[]): number | null {
  return values.length === 0 ? null : values.reduce((sum, value) => sum + value, 0) / values.length;
}

const present = (values: readonly (number | null)[]): number[] => values.flatMap((value) => value ?? []);

export interface SpeedFigures {
  /** The mean decode speed of the range. */
  readonly average: number | null;
  readonly peak: number | null;
  /** The mean prompt speed over the samples that processed a prompt. */
  readonly prompt: number | null;
  /** Whether any sample of the range decoded. */
  readonly hasData: boolean;
}

/** The speed figures of a grid. */
export function speedFigures(grid: Grid): SpeedFigures {
  const decodes = present(grid.decode);
  return {
    average: mean(decodes),
    peak: decodes.length === 0 ? null : Math.max(...decodes),
    prompt: mean(present(grid.prompt)),
    hasData: decodes.length > 0,
  };
}

// --- the same figures from the engine's per-request figures -------------------------------------

/** What the speed chart draws: the dots, their times, and the request behind each one. */
export interface SpeedSeries {
  readonly times: readonly number[];
  readonly decode: readonly (number | null)[];
  /** The requests of the dots, in the same order; `null` when the dots are the 5 s samples. */
  readonly requests: readonly SpeedRequest[] | null;
}

/**
 * Everything the speed card says about a range. A tokens-per-second is a generation speed: the
 * engine's own per-request figure, token-weighted, where the engine gives one. The 5 s samples of
 * the ring are the fallback of an engine that reports none, and the model names which of the two
 * the person is looking at, so the card can call a throughput a throughput.
 */
export interface SpeedModel {
  /** `requests`: the engine's per-request figures; `samples`: the 5 s means; `none`: neither has a number. */
  readonly source: 'requests' | 'samples' | 'none';
  /** The hero: the token-weighted decode speed of the range's requests, else the samples' mean. */
  readonly average: number | null;
  /** The fastest request of the range, else the highest sample. */
  readonly peak: number | null;
  /** The prompt speed: new tokens over the engine's prompt-read time, else the samples' mean. */
  readonly prompt: number | null;
  /** Whether the prompt figure is the per-request maths (`true`) or the samples' mean (`false`). */
  readonly promptFromRequests: boolean;
  /** The per-request prompt figure with what a reader needs beside it; `null` where the range read nothing new. */
  readonly promptDetail: PromptSpeed | null;
  /** How deep the context was while the decode figure was measured; `null` when the figure is not per request. */
  readonly depthTokens: number | null;
  /** True when the engine inferred the requests the hero is built from, rather than measuring them. */
  readonly approximate: boolean;
  /** The dots and their trend. */
  readonly series: SpeedSeries;
  /** How many requests of the range the figures read; `null` when the daemon tells of none at all. */
  readonly requests: number | null;
  /** Whether there is anything to draw at all. */
  readonly hasData: boolean;
}

/** The fastest of a set of per-request decode figures. */
function peakOf(values: readonly (number | null)[]): number | null {
  const present = values.flatMap((value) => (value === null ? [] : [value]));
  return present.length === 0 ? null : Math.max(...present);
}

/**
 * The figures of a range, from the requests that ended in it and the grid of the daemon's samples.
 * The requests win wherever they exist: they are the engine's account of its own generation time.
 * `fromMs`/`toMs` are the range's ends; a request that ended at `toMs` is inside it.
 */
export function speedModelOf(grid: Grid, requests: readonly SpeedRequest[], fromMs: number, toMs: number): SpeedModel {
  const series = requestSeriesOf(requests, fromMs, toMs);
  const decode: DecodeSpeed | null = decodeSpeedOf(series.requests);
  const promptDetail: PromptSpeed | null = promptSpeedOf(series.requests);
  const samples = speedFigures(grid);
  const fromRequests = decode !== null;
  return {
    source: fromRequests ? 'requests' : samples.hasData ? 'samples' : 'none',
    average: fromRequests ? decode.tps : samples.average,
    peak: fromRequests ? peakOf(series.decode) : samples.peak,
    prompt: promptDetail !== null ? promptDetail.tps : samples.prompt,
    promptFromRequests: promptDetail !== null,
    promptDetail,
    depthTokens: fromRequests ? decode.depthTokens : null,
    approximate: fromRequests && decode.approximate,
    series: fromRequests ? series : { times: grid.times, decode: grid.decode, requests: null },
    requests: requests.length === 0 ? null : series.requests.length,
    hasData: fromRequests ? true : samples.hasData,
  };
}

// --- the gaps leases leave ------------------------------------------------------------------------

/** One stretch of the chart where the card was lent and the model drew nothing. */
export interface LeaseGap {
  readonly holder: string;
  readonly fromMs: number;
  /** The end of the lease; `nowMs` while it lasts. */
  readonly toMs: number;
  readonly ongoing: boolean;
}

export interface ActiveLease {
  readonly holder: string;
  readonly sinceMs: number;
}

/**
 * Whether the slots inside a lease are all empty. The edges are given half an interval of room: the
 * sample just before a lease and the one just after it lie at the lease's own times to within the
 * daemon's sampling jitter, and neither belongs to the lease.
 */
function drawnEmpty(grid: Grid, fromMs: number, toMs: number): boolean {
  let slots = 0;
  const room = grid.intervalMs / 2;
  for (let slot = 0; slot < grid.count; slot += 1) {
    const time = grid.times[slot] ?? 0;
    if (time <= fromMs + room || time >= toMs - room) continue;
    slots += 1;
    if (grid.decode[slot] !== null) return false;
  }
  return slots > 0;
}

/**
 * The leases whose time lies inside the grid and left a hole in it: those are the gaps the chart
 * draws, and each gets a label. A lease the chart still has samples for (a daemon that kept
 * sampling) has no gap and so no label.
 */
export function leaseGaps(grid: Grid, ended: readonly LeaseRecord[], active: readonly ActiveLease[], nowMs: number): readonly LeaseGap[] {
  const startMs = grid.times[0] ?? grid.endMs;
  const spans = [
    ...ended.map((lease): LeaseGap => ({ holder: lease.holder, fromMs: lease.started_ms, toMs: lease.ended_ms, ongoing: false })),
    ...active.map((lease): LeaseGap => ({ holder: lease.holder, fromMs: lease.sinceMs, toMs: nowMs, ongoing: true })),
  ];
  return spans
    .filter((span) => span.toMs > startMs && span.fromMs < grid.endMs && drawnEmpty(grid, span.fromMs, span.toMs))
    .sort((a, b) => a.fromMs - b.fromMs);
}
