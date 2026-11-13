// How fast a download of the setup goes and how long it still takes (WIN-165). The job says the bytes so
// far and the total, not a rate: the window keeps the byte counts it saw over the last seconds, with the
// time it saw them, and works the rate out from the first and the last of them. Pure: no React, no words.

/** One byte count, and when the window saw it (milliseconds, any clock that only moves on). */
export interface Sample {
  readonly at: number;
  readonly bytes: number;
}

/** The rate is the average over this much of the latest samples: long enough to smooth, short enough to follow. */
export const RATE_WINDOW_MS = 20_000;
/** Below this span the counts are too close together to say a rate. */
export const RATE_MIN_SPAN_MS = 2_000;

/**
 * The samples with `sample` added: the ones older than the window are dropped, and a count that went back
 * (a new file, a download that began again) starts over from it.
 */
export function withSample(samples: readonly Sample[], sample: Sample): readonly Sample[] {
  const last = samples.at(-1);
  if (last !== undefined && sample.bytes < last.bytes) return [sample];
  if (last?.bytes === sample.bytes && sample.at - last.at < RATE_MIN_SPAN_MS) return samples;
  return [...samples.filter((kept) => sample.at - kept.at <= RATE_WINDOW_MS), sample];
}

export interface Transfer {
  readonly bytesPerSecond: number;
  /** The seconds left at that rate, or `null` without a total. */
  readonly secondsLeft: number | null;
}

/** The rate and the time left, or `null` while the samples span too little or nothing moved. */
export function transferOf(samples: readonly Sample[], total: number | null): Transfer | null {
  const first = samples[0];
  const last = samples.at(-1);
  if (first === undefined || last === undefined) return null;
  const span = last.at - first.at;
  const moved = last.bytes - first.bytes;
  if (span < RATE_MIN_SPAN_MS || moved <= 0) return null;
  const bytesPerSecond = (moved * 1000) / span;
  const secondsLeft = total === null || total <= 0 ? null : Math.max(0, total - last.bytes) / bytesPerSecond;
  return { bytesPerSecond, secondsLeft };
}
