// No wait of the wizard is without an end. A step that waits for something the background service
// has to show (the row of a model that was just added, the model's estimate, the first answer after a
// start) gives it `WAIT_LIMIT_MS`; after that the step says in plain words that it is still waiting
// and offers to try again. The service of a first run starts by itself when the first model is in
// the catalog and takes a few seconds, so the limit is long enough for that and short enough for a
// person to stay.
import { useCallback, useEffect, useState } from 'react';

/** How long a step waits for the service before it says so. */
export const WAIT_LIMIT_MS = 20_000;

export interface WaitLimit {
  /** The wait has run out. It is false again while nothing is waited for, and after `again`. */
  readonly expired: boolean;
  /** Begins the wait again (a retry was made). */
  readonly again: () => void;
}

/**
 * Whether `waiting` has lasted `limitMs`; the clock restarts when `waiting` turns true, when `again`
 * is called, and when `waitingFor` changes (a second file chosen while the first is still awaited
 * gets a wait of its own).
 */
export function useWaitLimit(waiting: boolean, limitMs: number = WAIT_LIMIT_MS, waitingFor: unknown = null): WaitLimit {
  const [expired, setExpired] = useState(false);
  const [round, setRound] = useState(0);
  useEffect(() => {
    setExpired(false);
    if (!waiting) return undefined;
    const timer = window.setTimeout(() => {
      setExpired(true);
    }, limitMs);
    return () => {
      window.clearTimeout(timer);
    };
  }, [waiting, limitMs, round, waitingFor]);
  const again = useCallback(() => {
    setExpired(false);
    setRound((count) => count + 1);
  }, []);
  return { expired, again };
}
