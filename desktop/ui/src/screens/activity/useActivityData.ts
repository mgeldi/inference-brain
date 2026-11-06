// The reads the Activity screen makes for itself, each pulled by the page that draws it and, like
// the start page's, only while the window is shown (the pause contract): a hidden window makes no
// request, and the one read on its return catches up from data, so a chart never animates the time
// it was away. The reads of the optional `activity` slice are absent on a daemon that has none; the
// hook then answers `null` and the card says what it cannot tell.
import { useEffect, useMemo, useRef, useState } from 'react';

import type { TelemetryHistory } from '../../api';
import type { GatewayCounters, LeaseHistory, LogLine } from '../../api/activity';
import { useApi } from '../../app/AppContext';
import { visibleInterval } from '../../app/pause';
import { appendCapped, lastId, LOG_READ } from './log';

/** The counters are the gateway's own; a few seconds old is fresh enough for a page that is read. */
export const COUNTERS_EVERY_MS = 5000;
/** The persisted day moves a sample every couple of minutes. */
export const DAY_EVERY_MS = 60_000;
export const LEASES_EVERY_MS = 30_000;
/** The live tail asks this often. */
export const LOG_EVERY_MS = 2000;

/**
 * `read` now and then every `everyMs` while the window is shown. `read` may be `undefined` (the
 * daemon has no such read): the value stays `null` and nothing is asked. A read that fails keeps
 * the last answer; a page over a daemon that is gone shows its own state instead of this one.
 * `refresh` changes whenever the caller wants an extra read (a lease started or ended).
 */
export function usePolled<T>(read: (() => Promise<T>) | undefined, everyMs: number, refresh: unknown = null): T | null {
  const [value, setValue] = useState<T | null>(null);
  const latest = useRef(read);
  latest.current = read;
  const supported = read !== undefined;
  useEffect(() => {
    if (!supported) {
      setValue(null);
      return undefined;
    }
    let current = true;
    const pull = (): void => {
      latest
        .current?.()
        .then((next) => {
          if (current) setValue(next);
        })
        .catch(() => undefined);
    };
    pull();
    const stop = visibleInterval(pull, everyMs);
    return () => {
      current = false;
      stop();
    };
  }, [supported, everyMs, refresh]);
  return value;
}

/** A day of samples the daemon persisted; `null` while unread or when it keeps none. */
export function useLongHistory(): TelemetryHistory | null {
  const slice = useApi().activity;
  const read = useMemo(() => slice?.longHistory?.bind(slice), [slice]);
  return usePolled(read, DAY_EVERY_MS);
}

/** The leases that ended; re-read when the set of active leases changes. */
export function useLeaseHistory(activeKey: string): LeaseHistory | null {
  const slice = useApi().activity;
  const read = useMemo(() => slice?.leases?.bind(slice), [slice]);
  return usePolled(read, LEASES_EVERY_MS, activeKey);
}

/** The gateway's other counters. */
export function useCounters(): GatewayCounters | null {
  const slice = useApi().activity;
  const read = useMemo(() => slice?.counters?.bind(slice), [slice]);
  return usePolled(read, COUNTERS_EVERY_MS);
}

export interface LogState {
  /** Whether the daemon has a log read. */
  readonly available: boolean;
  /** Whether the first read has answered. */
  readonly loaded: boolean;
  /** Oldest first, never more than the cap. */
  readonly lines: readonly LogLine[];
}

/**
 * The daemon's log: one read for what is there, then, while `live`, a read every two seconds for the
 * lines after the newest one the window has. The window keeps the newest `LOG_CAP` lines.
 */
export function useLogTail(live: boolean): LogState {
  const slice = useApi().activity;
  const read = useMemo(() => slice?.logTail?.bind(slice), [slice]);
  const [lines, setLines] = useState<readonly LogLine[]>([]);
  const [loaded, setLoaded] = useState(false);
  const newest = useRef<number | null>(null);
  const available = read !== undefined;
  useEffect(() => {
    if (read === undefined) return undefined;
    let current = true;
    const pull = (): void => {
      read(newest.current, LOG_READ)
        .then((tail) => {
          if (!current) return;
          setLines((before) => {
            const next = appendCapped(before, tail.lines);
            newest.current = lastId(next);
            return next;
          });
          setLoaded(true);
        })
        .catch(() => undefined);
    };
    pull();
    const stop = live ? visibleInterval(pull, LOG_EVERY_MS) : () => undefined;
    return () => {
      current = false;
      stop();
    };
  }, [read, live]);
  return { available, loaded, lines };
}
