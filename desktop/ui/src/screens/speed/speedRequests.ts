// Which requests the speed figures read, out of the two lists the daemon tells. The dashboard carries
// the last requests of the launch (`telemetry.recent_requests`, 32 of them); `GET /telemetry/requests`
// carries the ledger the daemon keeps past them (`src/request_history.rs`), bounded by count and read
// by the pages that draw a speed figure over a range longer than the last few — a cheap dashboard
// poll carries no list of requests at all. The two lists overlap, so the pair is joined on what
// identifies a request and served newest-first, the order every list of the daemon is in.
//
// A daemon without that route — an older one — answers with the ring alone, and `cap` says how far
// the pages can see: a range whose requests reach it counts as many as the daemon remembers, not all
// there was, and the card marks the count with a `+`. Pure: the two documents in, the requests and
// the cap out, so a test can feed it both lists and neither.
import type { Dashboard, TelemetryRequests } from '../../api';
import { RECENT_REQUESTS_CAP } from '../home/homeData';
import type { SpeedRequest } from './speedMath';

/** The most requests the daemon's ledger holds (`src/request_history.rs`'s `CAP`). The cap of the
 *  dashboard's ring of last requests is `homeData`'s `RECENT_REQUESTS_CAP`, the one place that name
 *  is written in the front end. */
export const REQUEST_HISTORY_CAP = 240;

/** One request as the daemon serves it, in either of its two lists. */
type WireRequest = Dashboard['telemetry'] extends infer T
  ? NonNullable<T> extends { recent_requests: readonly (infer R)[] }
    ? R
    : never
  : never;

/** The identity of one request as both lists name it: its end, and the work it did. */
function identityOf(request: SpeedRequest): string {
  return `${String(request.ended_ms)}:${String(request.prompt_tokens)}:${String(request.output_tokens)}`;
}

/** The daemon's requests as the maths reads them: every field the maths needs has a default. */
function normalized(list: readonly WireRequest[]): SpeedRequest[] {
  return list.map((request) => ({
    ended_ms: request.ended_ms,
    prompt_tokens: request.prompt_tokens,
    cached_tokens: request.cached_tokens,
    output_tokens: request.output_tokens,
    ttft_ms: request.ttft_ms,
    prompt_ms: request.prompt_ms ?? null,
    decode_tps: request.decode_tps,
    approximate: request.approximate,
  }));
}

/** What the pages work a speed figure out of: the requests, and how many the daemon keeps at most. */
export interface SpeedRequests {
  readonly requests: readonly SpeedRequest[];
  /** The most requests the daemon's lists can hold: at that number a range's count is a floor. */
  readonly cap: number;
}

/**
 * The requests a speed figure is worked out of: the ledger of the launch where the daemon has one,
 * widened by the last requests the dashboard publishes, newest first and no request kept twice.
 */
export function speedRequestsOf(telemetry: Dashboard['telemetry'], ledger: TelemetryRequests | null): SpeedRequests {
  const ring = normalized(telemetry?.recent_requests ?? []);
  const kept = normalized(ledger?.requests ?? []);
  if (kept.length === 0) return withFirst({ requests: ring, cap: RECENT_REQUESTS_CAP });
  const seen = new Set(kept.map(identityOf));
  const missing = ring.filter((request) => !seen.has(identityOf(request)));
  return withFirst({ requests: [...kept, ...missing], cap: Math.max(ledger?.kept ?? 0, REQUEST_HISTORY_CAP) });
}

/** Both lists belong to one launch: below the cap none was dropped, so the oldest is its first request. */
function withFirst(measured: SpeedRequests): SpeedRequests {
  const oldest = measured.requests.at(-1);
  if (oldest === undefined || measured.requests.length >= measured.cap) return measured;
  return { ...measured, requests: [...measured.requests.slice(0, -1), { ...oldest, first: true }] };
}
