// The GPU-lease card's rows: the leases that ended (what the daemon's history gives), how each
// ended, and how long the card was lent today. The lease that lasts comes from the status read, not
// from here. Pure.
import type { LeaseEnd, LeaseRecord } from '../../api/activity';
import type { MessageKey } from '../../i18n';
import { startOfDay } from './time';

export interface LeaseRow {
  readonly id: string;
  readonly holder: string;
  readonly pid: number | null;
  readonly fromMs: number;
  readonly toMs: number;
  readonly durationMs: number;
  readonly end: LeaseEnd;
  /** How long the model's memory took to come back; `null` when it was not restored. */
  readonly restoreMs: number | null;
}

/** The words of an ending, by the daemon's stable word. */
export const END_WORDS: Readonly<Record<LeaseEnd, MessageKey>> = {
  returned: 'activity.leases.endReturned',
  taken_back: 'activity.leases.endTakenBack',
  holder_gone: 'activity.leases.endGone',
  expired: 'activity.leases.endExpired',
  unknown: 'activity.leases.endUnknown',
};

/** The ended leases, newest first. */
export function leaseRows(records: readonly LeaseRecord[]): readonly LeaseRow[] {
  return records
    .map(
      (record): LeaseRow => ({
        id: record.id,
        holder: record.holder,
        pid: record.pid,
        fromMs: record.started_ms,
        toMs: record.ended_ms,
        durationMs: Math.max(0, record.ended_ms - record.started_ms),
        end: record.end,
        restoreMs: record.restore_ms,
      }),
    )
    .sort((a, b) => b.toMs - a.toMs);
}

/** How long the card was lent since midnight, counting the lease that lasts up to `nowMs`. */
export function lentToday(records: readonly LeaseRecord[], activeSinceMs: readonly number[], nowMs: number): number {
  const midnight = startOfDay(nowMs);
  const spans = [
    ...records.map((record) => [record.started_ms, record.ended_ms] as const),
    ...activeSinceMs.map((since) => [since, nowMs] as const),
  ];
  return spans.reduce((sum, [from, to]) => sum + Math.max(0, Math.min(to, nowMs) - Math.max(from, midnight)), 0);
}
