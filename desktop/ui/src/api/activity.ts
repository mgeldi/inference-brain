// What the Activity screen reads beyond the dashboard, the hour of speed samples and the product
// snapshot: the history of GPU leases, the gateway's own counters beyond the request telemetry, the
// daemon's log and a persisted day of samples. (The electricity price of the cost estimate is not
// here any more: it is the window's own preference, `energy_price` / `energy_currency` of `ui.toml`.)
// The daemon has no read for these yet (its leases are listed in `/status` only while they last, its
// logs are files, its history is one hour of the current launch), so they have no wire form today.
//
// Fixture-only for now: the fixture API answers them and the Tauri API does not, so a window over a
// real daemon draws the screen from what it has and says in words what it cannot tell. Every member
// is optional on its own: a daemon that grows a counters read before a log read shows the one and
// says nothing is read of the other. A later task gives the daemon documents for them and swaps the
// source; the screen reads them the same way. The readers are tolerant like `schemas.ts` (a missing
// key reads as its default, a word this build does not know reads as `unknown`) and repeat its
// private helpers.
import { z } from 'zod';

import type { TelemetryHistory } from './types';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const count = z
  .number()
  .nullish()
  .transform((value) => value ?? 0);

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

const str = z.string();
const num = z.number();

// --- words ---------------------------------------------------------------------------------------

/** How a lease ended: the holder gave the card back, the owner took it back, the holder's process went away, the time ran out. */
export const LEASE_ENDS = ['returned', 'taken_back', 'holder_gone', 'expired'] as const;
/** Why the gateway turned a request away, by the daemon's stable word (the names of its refusal events). */
export const REJECTION_REASONS = ['switch_dwell', 'switch_rate_limited', 'switch_backoff', 'gpu_lease_active'] as const;
/** The levels of a log line, lowest first. */
export const LOG_LEVELS = ['info', 'warn', 'error'] as const;

// --- the documents -------------------------------------------------------------------------------

/** One lease that has ended. The ones that last are in `status.lease.holders`. */
export const LeaseRecordSchema = z.object({
  id: str,
  holder: text,
  pid: maybe(num),
  started_ms: count,
  ended_ms: count,
  end: word(LEASE_ENDS),
  /** How long the model's memory took to come back after the lease, when it was restored. */
  restore_ms: maybe(num),
});

export const LeaseHistorySchema = z.object({ leases: list(LeaseRecordSchema) });

export const GatewayCountersSchema = z.object({
  connections: maybe(num),
  /** Requests turned away, by reason; `null` when the gateway does not count them. */
  rejected: maybe(z.object({ reasons: list(z.object({ reason: str, count })) })),
  switches: maybe(num),
  wakeups: maybe(num),
  largest_request_bytes: maybe(num),
  /** Requests by role name (`worker`, `approval`). */
  roles: list(z.object({ role: str, count })),
});

export const LogLineSchema = z.object({
  /** Counts up for ever within a daemon run; a read asks for the lines after the last id it has. */
  id: count,
  t_ms: count,
  level: word(LOG_LEVELS),
  /** `daemon`, `gateway`, `sidecar`, the engine's name, `installer`. */
  source: text,
  message: text,
});

export const LogTailSchema = z.object({ lines: list(LogLineSchema) });

/** The price of one kilowatt hour: an amount and an ISO 4217 currency code (the preferences' `energy_price`, `energy_currency`). */
export interface EnergyPrice {
  readonly per_kwh: number;
  readonly currency: string;
}

export type LeaseEnd = (typeof LEASE_ENDS)[number] | 'unknown';
export type LeaseRecord = z.output<typeof LeaseRecordSchema>;
export type LeaseHistory = z.output<typeof LeaseHistorySchema>;
export type GatewayCounters = z.output<typeof GatewayCountersSchema>;
export type LogLine = z.output<typeof LogLineSchema>;
export type LogTail = z.output<typeof LogTailSchema>;
export type LogLevel = (typeof LOG_LEVELS)[number] | 'unknown';

/**
 * The reads the Activity screen makes that the daemon cannot answer yet. Each member is optional:
 * absent means "this daemon cannot say", and the screen says so in the place where the number would
 * stand instead of drawing a zero.
 */
export interface ActivityApi {
  /** The leases that have ended, newest first. */
  readonly leases?: () => Promise<LeaseHistory>;
  /** What the gateway counted beyond `request_telemetry.gateway`. */
  readonly counters?: () => Promise<GatewayCounters>;
  /** The log lines after `afterId` (all of them when `null`), at most `limit`, oldest first. */
  readonly logTail?: (afterId: number | null, limit: number) => Promise<LogTail>;
  /** A day of samples the daemon keeps across launches: the 24 h range exists only with it. */
  readonly longHistory?: () => Promise<TelemetryHistory>;
}
