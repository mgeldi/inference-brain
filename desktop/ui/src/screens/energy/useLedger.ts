// One read of the daemon's energy ledger as a screen needs it: the answer for the question it asks
// now, whether the last read failed, and a way to ask again. The read is made when the screen opens
// and when the question or the price changes, then every `everyMs` while the window is shown (the
// pause contract of `visibleInterval`). A question about a period that is over is not asked again
// once it has been answered; while it has not, it is asked again every minute, like a question about
// the present, and `retry` asks at once. An answer for another question is never shown, a failed
// read never clears the answer a screen already has, and a failed read is `failed` only while there
// is no answer to show (a new question starts as "not asked yet", never as "failed").
import { useEffect, useRef, useState } from 'react';

import type { EnergyHistory, EnergyQuery } from '../../api/energy';
import { useApi } from '../../app/AppContext';
import { visibleInterval } from '../../app/pause';

/** How often a question that has not been answered is asked again. */
export const RETRY_EVERY_MS = 60_000;

export interface LedgerRead {
  /** The answer for the question; `null` until it has come. */
  readonly history: EnergyHistory | null;
  /** The last read failed and there is no answer yet. */
  readonly failed: boolean;
  /** Asks again at once. */
  readonly retry: () => void;
}

interface LedgerQuestion {
  /** Whether the daemon keeps a ledger: a daemon that does not is not asked. */
  readonly enabled: boolean;
  /** Names the question: the answer for another key is not shown. */
  readonly key: string;
  readonly ask: () => EnergyQuery;
  /** How often to ask again while the question is about the present; `null` for a past period. */
  readonly everyMs: number | null;
}

interface Answer {
  readonly key: string;
  readonly history: EnergyHistory;
}

/** The ledger's answer to `question`. */
export function useLedger({ enabled, key, ask, everyMs }: LedgerQuestion): LedgerRead {
  const slice = useApi().energy;
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const asking = useRef(ask);
  asking.current = ask;
  const active = enabled && slice !== undefined;
  useEffect(() => {
    if (!active) return undefined;
    let current = true;
    let answered = false;
    const pull = (): void => {
      if (answered && everyMs === null) return;
      slice
        .history(asking.current())
        .then((history) => {
          if (!current) return;
          answered = true;
          setAnswer({ key, history });
          setFailure(null);
        })
        .catch(() => {
          if (current) setFailure(key);
        });
    };
    pull();
    const stop = visibleInterval(pull, everyMs ?? RETRY_EVERY_MS);
    return () => {
      current = false;
      stop();
    };
  }, [active, slice, key, everyMs, attempt]);
  const history = active && answer?.key === key ? answer.history : null;
  return {
    history,
    failed: active && history === null && failure === key,
    retry: () => {
      setFailure(null);
      setAttempt((count) => count + 1);
    },
  };
}
