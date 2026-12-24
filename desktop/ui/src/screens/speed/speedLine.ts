// The line of the answer-speed chart, the same on the start page and in Activity: one dot per
// finished request, and a trend through those dots and through what the engine had generated at each
// 5-second sample, so a long answer is a curve while it is written and not one dot at its end. A
// sample counts by the engine's own decoding time (tokens over the seconds it decoded), never by the
// wall clock; a sample without that time stays out. Pure, so a test can run it over samples.
import type { Dashboard, TelemetryHistory } from '../../api';
import { rollingMedian } from '../../components/charts/trend';

/** The least tokens between two samples that say a speed: fewer are the edge of an answer. */
export const MIN_SAMPLE_TOKENS = 8;

export interface SpeedDots {
  readonly times: readonly number[];
  readonly decode: readonly (number | null)[];
}

export interface SpeedLine {
  /** The moments of the dots and of the samples, oldest first. */
  readonly times: readonly number[];
  /** The dots alone; `null` at a sample's moment. */
  readonly dots: readonly (number | null)[];
  readonly trend: readonly (number | null)[];
}

/** The decode speed between each two neighbouring samples inside `[fromMs, toMs]`. */
export function sampledSpeeds(history: TelemetryHistory | null, fromMs: number, toMs: number): readonly (readonly [number, number])[] {
  const samples = history?.samples ?? [];
  return samples.flatMap((sample, index): (readonly [number, number])[] => {
    const before = samples[index - 1];
    if (before === undefined || sample.t_ms < fromMs || sample.t_ms > toMs) return [];
    if (sample.generated === null || before.generated === null || sample.decode_s === null || before.decode_s === null) return [];
    const tokens = sample.generated - before.generated;
    const seconds = sample.decode_s - before.decode_s;
    return tokens >= MIN_SAMPLE_TOKENS && seconds > 0 ? [[sample.t_ms, tokens / seconds]] : [];
  });
}

/**
 * The dots, joined by the samples, and the trend through both over `trendMs`. Where nothing was
 * generated for longer than that, an empty moment breaks the line: it never bridges idle time.
 */
export function speedLineOf(dots: SpeedDots, samples: readonly (readonly [number, number])[], trendMs: number): SpeedLine {
  const measured = [
    ...dots.times.map((at, index) => ({ at, dot: dots.decode[index] ?? null, speed: dots.decode[index] ?? null })),
    ...samples.map(([at, speed]) => ({ at, dot: null, speed })),
  ].sort((left, right) => left.at - right.at);
  const points = measured.flatMap((point, index) => {
    const before = measured[index - 1];
    return before !== undefined && point.at - before.at > trendMs ? [{ at: before.at + 1, dot: null, speed: null }, point] : [point];
  });
  const times = points.map((point) => point.at);
  const speeds = points.map((point) => point.speed);
  const trend = rollingMedian(times, speeds, trendMs).map((value, index) => (points[index]?.speed === null && isBreak(times, index, trendMs) ? null : value));
  return { times, dots: points.map((point) => point.dot), trend };
}

/** Whether the next moment lies further off than `trendMs`: the point is the empty one that breaks the line. */
function isBreak(times: readonly number[], index: number, trendMs: number): boolean {
  const next = times[index + 1];
  return next !== undefined && next - (times[index] ?? 0) >= trendMs;
}

/** What the model does with a request at this moment: it writes at a speed, or it still reads the prompt. */
export interface RunningNow {
  /** Tokens per second of the answer that is written; `null` while the prompt is read. */
  readonly speed: number | null;
}

/** The request that runs now, as the engine says it; `null` while none does or no speed is known yet. */
export function runningNowOf(telemetry: Dashboard['telemetry']): RunningNow | null {
  if (telemetry === null || telemetry.stale) return null;
  const { phase, decode_tps: speed } = telemetry.current;
  if (phase === 'prefill') return { speed: null };
  return phase === 'decode' && speed !== null && speed > 0 ? { speed } : null;
}
