// The two reads the start page makes for itself: where the public port stands (address, port, key
// policy) and the hour of speed samples. Everything else it shows comes from the store. Both are
// pulled by the page that draws them; the history only while the window is shown (the pause
// contract) and it catches up once when the window comes back.
import { useEffect, useState } from 'react';

import type { GatewayInfo, TelemetryHistory, TelemetryRequests } from '../../api';
import { useApi, useAppState } from '../../app/AppContext';
import { visibleInterval } from '../../app/pause';

/** The history has a 5 s granularity (`/telemetry/history`): asking more often finds nothing new. */
export const HISTORY_EVERY_MS = 5000;

/** The public port as the shell reads it; `null` until read, and again when the daemon does not answer. */
export function useGateway(): GatewayInfo | null {
  const api = useApi();
  const connection = useAppState((state) => state.connection);
  const port = useAppState((state) => state.dashboard?.status.port ?? null);
  const [gateway, setGateway] = useState<GatewayInfo | null>(null);
  useEffect(() => {
    if (connection === 'gone' || connection === 'unknown') return undefined;
    let current = true;
    api
      .gateway()
      .then((info) => {
        if (current) setGateway(info);
      })
      .catch(() => {
        if (current) setGateway(null);
      });
    return () => {
      current = false;
    };
  }, [api, connection, port]);
  return gateway;
}

/**
 * The speed samples of the current launch while `enabled` (a model is serving). Reads at once, then
 * every 5 s while the window is shown; a window that was hidden reads once on its return.
 */
export function useSpeedHistory(enabled: boolean, launch: number | null): TelemetryHistory | null {
  const api = useApi();
  const [history, setHistory] = useState<TelemetryHistory | null>(null);
  useEffect(() => {
    if (!enabled) {
      setHistory(null);
      return undefined;
    }
    let current = true;
    const read = (): void => {
      api
        .telemetryHistory()
        .then((next) => {
          if (current) setHistory(next);
        })
        .catch(() => {
          if (current) setHistory(null);
        });
    };
    read();
    const stop = visibleInterval(read, HISTORY_EVERY_MS);
    return () => {
      current = false;
      stop();
    };
  }, [api, enabled, launch]);
  return history;
}

/**
 * The launch's finished requests past the last few, while `enabled` (a model is serving): the
 * per-request decode and prompt-read times the speed figures of a range over the last few minutes
 * are worked out of. Read at once, then every 5 s with the samples; a daemon without the route
 * answers with an error, and the pages use the dashboard's last requests and mark the count.
 */
export function useRequestHistory(enabled: boolean, launch: number | null): TelemetryRequests | null {
  const api = useApi();
  const [ledger, setLedger] = useState<TelemetryRequests | null>(null);
  useEffect(() => {
    if (!enabled) {
      setLedger(null);
      return undefined;
    }
    let current = true;
    const read = (): void => {
      api
        .telemetryRequests()
        .then((next) => {
          if (current) setLedger(next);
        })
        .catch(() => {
          if (current) setLedger(null);
        });
    };
    read();
    const stop = visibleInterval(read, HISTORY_EVERY_MS);
    return () => {
      current = false;
      stop();
    };
  }, [api, enabled, launch]);
  return ledger;
}
