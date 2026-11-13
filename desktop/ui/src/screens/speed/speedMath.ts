// The speed figures a person reads, worked out of what the engine said about each finished
// request. Two rules hold here, and they are the whole point of the module:
//
//  * A tokens-per-second is generation speed — tokens divided by the time the engine spent
//    generating or reading them — never tokens divided by wall-clock time. A window that counts
//    prefill, tool time and idle in its denominator is a throughput, not a speed, and is not what
//    a hero figure shows.
//  * A prompt's new part can always be measured: at 99,9 % cache everything that is not cache was
//    read, so the new tokens over the engine's own prompt-read time is a real prefill speed for
//    every request that read something. No minimum size: a 10-token part of a 320K prompt is a
//    measurement, and the median of those parts is said beside the figure so it can be read.
//
// Where an engine names no prompt-read time, the time to the first token stands in and the figure
// is marked approximate. A range that holds no request has no figure and says so; nothing here
// becomes a zero. Pure, so a test can run it over synthetic requests. Start at `promptSpeedOf` and
// `decodeSpeedOf`.

/** One finished request, as the daemon's `recent_requests` and its per-request history serve it. */
export interface SpeedRequest {
  /** Unix milliseconds at which the request ended. */
  readonly ended_ms: number;
  readonly prompt_tokens: number;
  readonly cached_tokens: number;
  readonly output_tokens: number;
  /** Time to the first output token; `null` when the engine does not tell. */
  readonly ttft_ms: number | null;
  /** The engine's own time reading the prompt, in milliseconds; absent where it reports none. */
  readonly prompt_ms?: number | null;
  /** This request's own decode speed; `null` when the engine reports none for it. */
  readonly decode_tps: number | null;
  /** True when the engine's figures for this request were inferred from samples. */
  readonly approximate: boolean;
  /** True for the first request of the launch, whose prompt read also warmed the engine up. */
  readonly first?: boolean;
}

/** A number that is a number: finite and above zero, or nothing. */
const counted = (value: number | null | undefined): number | null =>
  value !== null && value !== undefined && Number.isFinite(value) && value > 0 ? value : null;

/** The middle of `values`: the middle one for an odd count, the mean of the two in the middle for an even one. */
export function medianOf(values: readonly number[]): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((left, right) => left - right);
  const low = sorted[Math.floor((sorted.length - 1) / 2)] ?? 0;
  const high = sorted[Math.ceil((sorted.length - 1) / 2)] ?? 0;
  return (low + high) / 2;
}

/** The tokens a request read that were not already in the cache: what its prefill time belongs to. */
export function newTokensOf(request: SpeedRequest): number {
  const cached = Math.min(request.cached_tokens, request.prompt_tokens);
  return Math.max(0, request.prompt_tokens - cached);
}

/**
 * The time the engine spent reading the new part of one prompt, in milliseconds: its own
 * prompt-read time, and where it reports none, the time to the first token (which is mostly that
 * reading, plus what the engine spent before the first token). `null` when it says neither.
 */
function readMsOf(request: SpeedRequest): { readonly ms: number; readonly approximate: boolean } | null {
  const promptMs = counted(request.prompt_ms ?? null);
  if (promptMs !== null) return { ms: promptMs, approximate: false };
  const ttft = counted(request.ttft_ms);
  return ttft === null ? null : { ms: ttft, approximate: true };
}

/** The prompt speed of a set of requests, and what a reader needs beside it to judge the figure. */
export interface PromptSpeed {
  /** All the new tokens over all the time the engines spent reading them, tokens per second. */
  readonly tps: number;
  /** The new tokens the figure is built from. */
  readonly newTokens: number;
  /** The middle of the new parts: how much a request of this traffic reads at all. */
  readonly medianNewTokens: number;
  /** The share of the prompts that came from the cache, `0..=1`. */
  readonly cacheShare: number;
  /** True when at least one request's reading time is the time to its first token, not a measured prompt time. */
  readonly approximate: boolean;
  /** How many requests the figure is built from. */
  readonly requests: number;
}

/** How many times the new tokens of all the later requests a first request must read to stay in the prompt speed. */
export const FIRST_OUTWEIGHS = 10;

/**
 * The real prefill speed of `requests`: new (uncached) prompt tokens divided by the time the
 * engine itself spent reading them, token-weighted over the whole set. A request that read nothing
 * new adds nothing; a set that read nothing new has no figure (`null`), never a zero.
 *
 * The first request of a launch is left out while another one read something: its prompt time
 * holds the engine's warm-up, and short prompts weigh it many times over (a Strata model that read
 * at 190-200 t/s showed 30). A first request that read {@link FIRST_OUTWEIGHS} times what all the
 * others read stays in: a long prompt outweighs the warm-up, and the few new tokens of a cached
 * repeat are no prompt speed of their own (Activity said 75 t/s for a prompt read at 1 824 t/s).
 * Alone it is still the only figure there is.
 */
export function promptSpeedOf(all: readonly SpeedRequest[]): PromptSpeed | null {
  const readable = (request: SpeedRequest): number => (readMsOf(request) === null ? 0 : newTokensOf(request));
  const warm = all.filter((request) => request.first !== true);
  const warmTokens = warm.reduce((sum, request) => sum + readable(request), 0);
  const firstTokens = all.reduce((sum, request) => sum + (request.first === true ? readable(request) : 0), 0);
  const requests = warmTokens > 0 && firstTokens < FIRST_OUTWEIGHS * warmTokens ? warm : all;
  let newTokens = 0;
  let readMs = 0;
  let prompts = 0;
  let cached = 0;
  let approximate = false;
  const parts: number[] = [];
  for (const request of requests) {
    const tokens = newTokensOf(request);
    prompts += request.prompt_tokens;
    cached += Math.min(request.cached_tokens, request.prompt_tokens);
    if (tokens === 0) continue;
    const read = readMsOf(request);
    if (read === null) continue;
    newTokens += tokens;
    readMs += read.ms;
    parts.push(tokens);
    approximate ||= read.approximate;
  }
  const seconds = counted(readMs / 1000);
  if (seconds === null || newTokens === 0) return null;
  return {
    tps: newTokens / seconds,
    newTokens,
    medianNewTokens: medianOf(parts) ?? 0,
    cacheShare: prompts > 0 ? cached / prompts : 0,
    approximate,
    requests: parts.length,
  };
}

/** The decode speed of a set of requests, with the context depth it was measured at. */
export interface DecodeSpeed {
  /** The engine's per-request figures, weighted by the tokens each request answered. */
  readonly tps: number;
  /** The answer tokens the figure is built from. */
  readonly tokens: number;
  /** How many requests the figure is built from. */
  readonly requests: number;
  /** True when the engine inferred at least one of its requests from samples. */
  readonly approximate: boolean;
  /** The middle of the prompts of those requests: how deep the context was while it answered. */
  readonly depthTokens: number;
}

/**
 * The generation speed of `requests`: the engines' own per-request decode figures, weighted by the
 * tokens each request answered. A request the engine gives no figure for adds nothing; a set with
 * none has no figure (`null`).
 */
export function decodeSpeedOf(requests: readonly SpeedRequest[]): DecodeSpeed | null {
  let weighted = 0;
  let tokens = 0;
  let approximate = false;
  const depths: number[] = [];
  for (const request of requests) {
    const tps = counted(request.decode_tps);
    const answered = counted(request.output_tokens);
    if (tps === null || answered === null) continue;
    weighted += tps * answered;
    tokens += answered;
    depths.push(request.prompt_tokens);
    approximate ||= request.approximate;
  }
  if (tokens === 0) return null;
  return {
    tps: weighted / tokens,
    tokens,
    requests: depths.length,
    approximate,
    depthTokens: medianOf(depths) ?? 0,
  };
}

/**
 * The least answer tokens a decode figure of the latest requests is said as the model's speed on:
 * one short answer (a dozen tokens, a load counted in) read "≈ 19 Tokens/s" for a model measured at
 * 426,5. Below it the figure is no speed of the model.
 */
export const MIN_SPEED_TOKENS = 256;

/** Whether `decode` rests on enough answer tokens to be said as the model's speed. */
export function enoughTokens(decode: DecodeSpeed | null): decode is DecodeSpeed {
  return decode !== null && decode.tokens >= MIN_SPEED_TOKENS;
}

/**
 * What a speed card says and draws of the requests of a range, by the one rule of {@link enoughTokens}:
 * the decode figure said as the model's speed and the line of the requests' speeds on the grid of
 * `times`, or neither where the answers are too short for a speed. After answers of 16 and 4 tokens
 * the head said "–" while the line drew 59 to 69 tok/s of a model measured at 117,7. `answered` says
 * the engine gave per-request figures at all, so the samples do not stand in for answers too short.
 */
export function rangeSpeedOf(
  times: readonly number[],
  requests: readonly SpeedRequest[],
): { readonly answered: boolean; readonly decode: DecodeSpeed | null; readonly values: readonly (number | null)[] } {
  const decode = decodeSpeedOf(requests);
  const answered = decode !== null;
  if (enoughTokens(decode)) return { answered, decode, values: slotValuesOf(times, requests) };
  return { answered, decode: null, values: times.map(() => null) };
}

/** The requests that ended inside `(fromMs, toMs]`, oldest first. */
export function requestsInRange(requests: readonly SpeedRequest[], fromMs: number, toMs: number): readonly SpeedRequest[] {
  return requests
    .filter((request) => request.ended_ms > fromMs && request.ended_ms <= toMs)
    .slice()
    .sort((left, right) => left.ended_ms - right.ended_ms);
}

/** The chart's dots: one per request, at the moment it ended, at the speed that request answered. */
export interface RequestSeries {
  /** The time of each dot, oldest first (a request without a speed has a time and no value). */
  readonly times: readonly number[];
  /** The request's own decode speed; `null` where the engine has none for it, so the dot is absent. */
  readonly decode: readonly (number | null)[];
  /** The request behind each point, in the same order: what its tooltip says. */
  readonly requests: readonly SpeedRequest[];
}

/** The per-request series of the requests that ended inside `(fromMs, toMs]`, oldest first. */
export function requestSeriesOf(requests: readonly SpeedRequest[], fromMs: number, toMs: number): RequestSeries {
  const inside = requestsInRange(requests, fromMs, toMs);
  return {
    times: inside.map((request) => request.ended_ms),
    decode: inside.map((request) => counted(request.decode_tps)),
    requests: inside,
  };
}

/**
 * The requests laid on an evenly spaced grid, oldest slot first: one value per slot, the decode
 * speed of the requests that ended there, weighted by the tokens they answered, and `null` where no
 * request ended. This is the shape of the start page's line chart, which draws slots of equal width:
 * the line is the engine's own per-request speed at the moment each request ended, held until the
 * next one for at most `SPEED_HOLD_MS`, and a longer stretch with no request is a gap in it, never a
 * flat line through idle time and never a zero. A request outside the grid has
 * no slot and is left out; a grid of one slot has no width to place anything on.
 */
export function slotValuesOf(times: readonly number[], requests: readonly SpeedRequest[]): readonly (number | null)[] {
  if (times.length < 2) return times.map(() => null);
  const first = times[0] ?? 0;
  const interval = (times[1] ?? 0) - first;
  const slots: SpeedRequest[][] = Array.from({ length: times.length }, () => []);
  if (interval > 0) {
    for (const request of requests) {
      const slot = Math.round((request.ended_ms - first) / interval);
      if (slot < 0 || slot >= times.length) continue;
      slots[slot]?.push(request);
    }
  }
  const placed = slots.map((inSlot) => decodeSpeedOf(inSlot.filter((request) => request.decode_tps !== null))?.tps ?? null);
  return holdUntilNext(placed, interval);
}

/** How long a request's speed stands on the line before the stretch counts as idle: requests of one
 *  working session come every few seconds, a pause longer than this is a gap. */
export const SPEED_HOLD_MS = 30_000;

/**
 * Each request's speed stands until the next request ends, for at most `SPEED_HOLD_MS`: requests are
 * single moments, a few seconds apart, and a line of equal-width slots draws nothing between two
 * slots that are not neighbours. So the line is the speed of the latest request while work goes on,
 * and a gap once nothing ended for longer than the hold — never a flat line through idle time.
 */
function holdUntilNext(values: readonly (number | null)[], interval: number): readonly (number | null)[] {
  if (interval <= 0) return values;
  const holdSlots = Math.floor(SPEED_HOLD_MS / interval);
  let last: number | null = null;
  let since = 0;
  return values.map((value) => {
    if (value !== null) {
      last = value;
      since = 0;
      return value;
    }
    since += 1;
    return last !== null && since <= holdSlots ? last : null;
  });
}
