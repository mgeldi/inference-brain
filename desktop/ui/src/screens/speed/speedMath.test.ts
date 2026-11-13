// The speed figures a person reads, worked out of the engine's own per-request figures.
// The synthetic requests below are the machine the owner described: a 300K-token context whose
// prompt is 99,9 % cache, so every request reads only a couple of hundred new tokens, and the
// window's tokens-per-second of the wall clock read far below what the engine answered at.
import { describe, expect, it } from 'vitest';

import {
  decodeSpeedOf,
  medianOf,
  newTokensOf,
  promptSpeedOf,
  rangeSpeedOf,
  slotValuesOf,
  SPEED_HOLD_MS,
  requestSeriesOf,
  requestsInRange,
  type SpeedRequest,
} from './speedMath';

const SECOND = 1000;
const MINUTE = 60 * SECOND;

/** One finished request: the fields of the daemon's `recent_requests`, with the engine's own
 *  prompt-read time (`prompt_ms`) where the engine reports one. */
function request(patch: Partial<SpeedRequest> & { ended_ms?: number } = {}): SpeedRequest {
  return {
    ended_ms: 0,
    prompt_tokens: 320_000,
    cached_tokens: 319_840,
    output_tokens: 300,
    ttft_ms: 160,
    prompt_ms: 30,
    decode_tps: 175,
    approximate: false,
    ...patch,
  };
}

describe('the new part of a prompt', () => {
  it('is the prompt less its cache, and never negative', () => {
    expect(newTokensOf(request())).toBe(160);
    expect(newTokensOf(request({ cached_tokens: 320_000 }))).toBe(0);
    expect(newTokensOf(request({ cached_tokens: 400_000 }))).toBe(0);
  });
});

describe('the prompt speed', () => {
  it('is the new tokens over the time the engine spent reading them', () => {
    // 160 new tokens read in 30 ms is 5,333 tokens per second: the 300K of cache is not read at all.
    const figure = promptSpeedOf([request()]);
    expect(figure?.tps).toBeCloseTo(160 / 0.03, 6);
    expect(figure?.requests).toBe(1);
    expect(figure?.approximate).toBe(false);
  });

  it('is there for a tiny new part, where the wall clock has nothing', () => {
    // One request of 320,000 prompt tokens, 319,990 of them cache: 10 new tokens in 8 ms.
    const figure = promptSpeedOf([request({ cached_tokens: 319_990, prompt_ms: 8 })]);
    expect(figure?.tps).toBeCloseTo(1250, 6);
    expect(figure?.newTokens).toBe(10);
  });

  it('is the token-weighted mean: all the new tokens over all the reading time', () => {
    const figure = promptSpeedOf([
      request({ cached_tokens: 319_840, prompt_ms: 30 }), // 160 new tokens in 30 ms
      request({ cached_tokens: 319_000, prompt_ms: 500 }), // 1,000 new tokens in 500 ms
    ]);
    expect(figure?.tps).toBeCloseTo(1_160 / 0.53, 6);
    expect(figure?.newTokens).toBe(1_160);
    expect(figure?.requests).toBe(2);
  });

  it('falls back to the time to the first token, and says so, where the engine has no prompt time', () => {
    const figure = promptSpeedOf([request({ prompt_ms: null, ttft_ms: 120 })]);
    expect(figure?.tps).toBeCloseTo(160 / 0.12, 6);
    expect(figure?.approximate).toBe(true);
  });

  it('is marked approximate as soon as one request of it fell back', () => {
    const figure = promptSpeedOf([request({ prompt_ms: 30 }), request({ prompt_ms: null, ttft_ms: 120 })]);
    expect(figure?.approximate).toBe(true);
    expect(figure?.requests).toBe(2);
  });

  it('takes no part from a request with no time to read them', () => {
    const figure = promptSpeedOf([request({ prompt_ms: null, ttft_ms: null })]);
    expect(figure).toBeNull();
  });

  it('ignores a request that read nothing new, and is absent when every request read nothing', () => {
    const figure = promptSpeedOf([
      request({ cached_tokens: 320_000, prompt_ms: 5 }),
      request({ cached_tokens: 319_840, prompt_ms: 30 }),
    ]);
    expect(figure?.requests).toBe(1);
    expect(figure?.newTokens).toBe(160);
    expect(promptSpeedOf([request({ cached_tokens: 320_000 }), request({ prompt_tokens: 0, cached_tokens: 0 })])).toBeNull();
  });

  it('states the median of the new parts and the cache share of the prompts', () => {
    const figure = promptSpeedOf([
      request({ cached_tokens: 319_900 }), // 100 new
      request({ cached_tokens: 319_800 }), // 200 new
      request({ cached_tokens: 319_600 }), // 400 new
    ]);
    expect(figure?.medianNewTokens).toBe(200);
    expect(figure?.cacheShare).toBeCloseTo((319_900 + 319_800 + 319_600) / (320_000 * 3), 9);
  });

  it('is no cache share for a prompt that came whole from the machine', () => {
    // A cold prompt: everything of it was read, so none of it was cache.
    const figure = promptSpeedOf([request({ cached_tokens: 0, prompt_ms: 60_000 })]);
    expect(figure?.cacheShare).toBe(0);
    expect(figure?.tps).toBeCloseTo(320_000 / 60, 6);
  });

  it('leaves out the warm-up of the first request of a launch while another one read something', () => {
    // A Strata model after setup: the test request read 30 tokens in 1.2 s while the engine warmed
    // up, two later ones read 20 tokens each at 200 t/s. Weighed together they read as 36 t/s.
    const first = request({ prompt_tokens: 30, cached_tokens: 0, prompt_ms: 1200, first: true });
    const later = request({ prompt_tokens: 20, cached_tokens: 0, prompt_ms: 100 });
    expect(promptSpeedOf([later, later, first])?.tps).toBeCloseTo(200, 6);
    expect(promptSpeedOf([first])?.tps).toBeCloseTo(25, 6);
  });

  it('keeps a long first prompt beside the cached repeat that followed it (WIN-244)', () => {
    // Swift read 1 983 new tokens at 1 824 t/s; the same prompt again read 5 new tokens in 66 ms.
    // Activity said "Prompt 75 tokens/s": the repeat's tail alone.
    const first = request({ prompt_tokens: 1988, cached_tokens: 5, prompt_ms: (1983 / 1824) * 1000, first: true });
    const repeat = request({ prompt_tokens: 1988, cached_tokens: 1983, prompt_ms: 66 });
    const figure = promptSpeedOf([first, repeat]);
    expect(figure?.requests).toBe(2);
    expect(figure?.tps).toBeGreaterThan(1500);
  });
});

describe('the decode speed', () => {
  it('is the engine\'s per-request figure, weighted by the tokens it answered', () => {
    const figure = decodeSpeedOf([
      request({ decode_tps: 100, output_tokens: 1_000 }),
      request({ decode_tps: 200, output_tokens: 10 }),
    ]);
    expect(figure?.tps).toBeCloseTo((100 * 1_000 + 200 * 10) / 1_010, 6);
    expect(figure?.tokens).toBe(1_010);
    expect(figure?.requests).toBe(2);
  });

  it('is not the mean of the samples, which counts the idle time', () => {
    // The wall clock of a 5 s window: 80 % of the time generating. The requests answered at 175.
    const figure = decodeSpeedOf([request({ decode_tps: 175 }), request({ decode_tps: 175, output_tokens: 600 })]);
    expect(figure?.tps).toBeCloseTo(175, 6);
  });

  it('is marked approximate when the engine inferred the request from its samples', () => {
    expect(decodeSpeedOf([request({ approximate: true })])?.approximate).toBe(true);
    expect(decodeSpeedOf([request()])?.approximate).toBe(false);
  });

  it('leaves out a request that has no figure of its own, and is absent when none has one', () => {
    expect(decodeSpeedOf([request({ decode_tps: null }), request({ decode_tps: 175 })])?.requests).toBe(1);
    expect(decodeSpeedOf([request({ decode_tps: null, output_tokens: 0 })])).toBeNull();
    expect(decodeSpeedOf([request({ decode_tps: 175, output_tokens: 0 })])).toBeNull();
  });

  it('names the context depth the speed was measured at: the median of the prompts', () => {
    const figure = decodeSpeedOf([
      request({ prompt_tokens: 280_000 }),
      request({ prompt_tokens: 320_000 }),
      request({ prompt_tokens: 300_000 }),
    ]);
    expect(figure?.depthTokens).toBe(300_000);
  });

  it('is absent for a range with no requests at all', () => {
    expect(decodeSpeedOf([])).toBeNull();
    expect(promptSpeedOf([])).toBeNull();
  });
});

describe('the requests of a range', () => {
  const now = 20 * MINUTE;

  it('keeps the ones that ended inside it and answers them oldest first', () => {
    const inside = requestsInRange(
      [request({ ended_ms: now }), request({ ended_ms: now - 4 * MINUTE }), request({ ended_ms: now - 9 * MINUTE })],
      now - 5 * MINUTE,
      now,
    );
    expect(inside.map((entry) => entry.ended_ms)).toEqual([now - 4 * MINUTE, now]);
  });

  it('takes the range as the open end and the closed now: the first millisecond inside counts', () => {
    const inside = requestsInRange([request({ ended_ms: now - 5 * MINUTE }), request({ ended_ms: now - 5 * MINUTE + 1 })], now - 5 * MINUTE, now);
    expect(inside.map((entry) => entry.ended_ms)).toEqual([now - 5 * MINUTE + 1]);
  });
});

describe('the chart of one dot per request', () => {
  const now = 10 * MINUTE;

  it('draws one point per request at the moment it ended, with its own speed', () => {
    const series = requestSeriesOf(
      [request({ ended_ms: now, decode_tps: 175 }), request({ ended_ms: now - 2 * MINUTE, decode_tps: 150, output_tokens: 20 })],
      now - 5 * MINUTE,
      now,
    );
    expect(series.times).toEqual([now - 2 * MINUTE, now]);
    expect(series.decode).toEqual([150, 175]);
    expect(series.requests).toHaveLength(2);
  });

  it('leaves a request without a figure out of the dots and keeps the times in order', () => {
    const series = requestSeriesOf([request({ ended_ms: now, decode_tps: 175 }), request({ ended_ms: now - MINUTE, decode_tps: null })], now - 5 * MINUTE, now);
    expect(series.times).toEqual([now - MINUTE, now]);
    expect(series.decode).toEqual([null, 175]);
  });

  it('is empty for a range that holds no request', () => {
    const series = requestSeriesOf([request({ ended_ms: now })], now - MINUTE, now - 60_000 - 1);
    expect(series.times).toEqual([]);
    expect(series.decode).toEqual([]);
  });
});

describe('the requests laid on the evenly spaced grid of the start page', () => {
  // The start page's chart is a line over slots of equal width: a request belongs to the slot of the
  // time it ended at, and its speed stands until the next request (at most SPEED_HOLD_MS); before the
  // first request, and after a longer pause, the line has a gap.
  const at = 20 * MINUTE;
  const grid = [at - 4 * SECOND, at - 3 * SECOND, at - 2 * SECOND, at - SECOND, at];

  it('puts a request in the slot of the time it ended at', () => {
    expect(slotValuesOf(grid, [request({ ended_ms: at - 2 * SECOND, decode_tps: 172 })])).toEqual([null, null, 172, 172, 172]);
  });

  it('takes the nearest slot for a time between two of them', () => {
    expect(slotValuesOf(grid, [request({ ended_ms: at - 2 * SECOND - 400, decode_tps: 160 })])).toEqual([null, null, 160, 160, 160]);
    expect(slotValuesOf(grid, [request({ ended_ms: at - 2 * SECOND - 600, decode_tps: 160 })])).toEqual([null, 160, 160, 160, 160]);
  });

  it('weighs two requests of one slot by the tokens they answered', () => {
    // 100 tokens at 150 and 300 tokens at 200: the tokens decide, as they do in every speed figure
    // of the app — (150·100 + 200·300) ÷ 400 = 187.5, not the mean of the two figures, 175.
    const values = slotValuesOf(grid, [
      request({ ended_ms: at - 2_400, decode_tps: 150, output_tokens: 100 }),
      request({ ended_ms: at - 1_600, decode_tps: 200, output_tokens: 300 }),
    ]);
    expect(values[2]).toBeCloseTo((150 * 100 + 200 * 300) / 400, 6);
    expect(values.slice(0, 2)).toEqual([null, null]);
    expect(values.slice(3)).toEqual([values[2], values[2]]);
  });

  it('leaves a slot empty when the request that ended there reports no figure', () => {
    expect(slotValuesOf(grid, [request({ ended_ms: at, decode_tps: null })])).toEqual([null, null, null, null, null]);
  });

  it('skips a request outside the grid and answers with one value per slot', () => {
    const values = slotValuesOf(grid, [
      request({ ended_ms: at - 9 * SECOND, decode_tps: 140 }),
      request({ ended_ms: at + 4 * SECOND, decode_tps: 140 }),
      request({ ended_ms: at - SECOND, decode_tps: 168 }),
    ]);
    expect(values).toEqual([null, null, null, 168, 168]);
  });

  it('holds a speed while work goes on and leaves a gap after a longer pause', () => {
    // A grid of 10 s slots over 90 s: one request at the start, nothing for 60 s, one at the end.
    const wide = Array.from({ length: 10 }, (_, slot) => at - (9 - slot) * 10 * SECOND);
    const values = slotValuesOf(wide, [
      request({ ended_ms: wide[0] ?? 0, decode_tps: 150 }),
      request({ ended_ms: wide[8] ?? 0, decode_tps: 190 }),
    ]);
    // Held for SPEED_HOLD_MS (three slots of 10 s), then a gap, then the next request, held again.
    expect(values).toEqual([150, 150, 150, 150, null, null, null, null, 190, 190]);
    expect(SPEED_HOLD_MS).toBe(30_000);
  });

  it('is all gaps for a grid with no width to place a request on', () => {
    expect(slotValuesOf([at], [request({ ended_ms: at, decode_tps: 172 })])).toEqual([null]);
    expect(slotValuesOf([], [])).toEqual([]);
  });
});

describe('the median', () => {
  it('is the middle of an odd count and the mean of the two in the middle of an even one', () => {
    expect(medianOf([3, 1, 2])).toBe(2);
    expect(medianOf([4, 1, 3, 2])).toBe(2.5);
    expect(medianOf([7])).toBe(7);
    expect(medianOf([])).toBeNull();
  });
});

describe('what the start page says and draws of a range', () => {
  const at = 20 * MINUTE;
  const grid = [at - 4 * SECOND, at - 3 * SECOND, at - 2 * SECOND, at - SECOND, at];

  it('draws no line of answers too short for a speed, as the head gives no figure of them', () => {
    // Answers of 16 and 4 tokens: the head said "–", the line drew 59 to 69 tok/s of a model measured at 117,7.
    const short = [request({ ended_ms: at - 3 * SECOND, output_tokens: 16, decode_tps: 58.9 }), request({ ended_ms: at - SECOND, output_tokens: 4, decode_tps: 68.8 })];
    expect(rangeSpeedOf(grid, short)).toEqual({ answered: true, decode: null, values: [null, null, null, null, null] });
  });

  it('draws the line and gives the figure from enough answer tokens on', () => {
    const long = [request({ ended_ms: at - 2 * SECOND, output_tokens: 300, decode_tps: 117.7 })];
    const spoken = rangeSpeedOf(grid, long);
    expect(spoken.decode?.tps).toBe(117.7);
    expect(spoken.values).toEqual([null, null, 117.7, 117.7, 117.7]);
  });

  it('says the engine gave no request figure at all, so the samples stand in', () => {
    expect(rangeSpeedOf(grid, [request({ ended_ms: at, decode_tps: null })])).toEqual({ answered: false, decode: null, values: [null, null, null, null, null] });
  });
});
