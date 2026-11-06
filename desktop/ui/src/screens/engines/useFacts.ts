// The engine facts of the daemon (`api/engines.ts`), read when the page opens and again whenever the
// registered runtimes change; `null` when the daemon has none to give, which the screen draws from the
// product snapshot alone. A read that fails is the same as having none: the rows are still true.
import { useCallback, useEffect, useState } from 'react';

import type { IbApi } from '../../api';
import type { EngineFacts } from '../../api/engines';

export interface Facts {
  readonly facts: EngineFacts | null;
  /** Reads them again (after a change, or when the person asks). */
  readonly reload: () => Promise<void>;
  /** Whether the daemon can say anything of them at all. */
  readonly available: boolean;
  /** The first read is over (or there is nothing to read): the screen can draw without changing its mind. */
  readonly loaded: boolean;
  /** When the facts were last read (the window's clock), or `null` before the first read. */
  readonly readAtMs: number | null;
}

/** `watch` changes whenever what the facts describe may have: the registered runtimes. */
export function useFacts(api: IbApi, watch: string): Facts {
  const [facts, setFacts] = useState<EngineFacts | null>(null);
  const [read, setRead] = useState(false);
  const [readAtMs, setReadAtMs] = useState<number | null>(null);
  const source = api.engines;
  const reload = useCallback(async (): Promise<void> => {
    if (source === undefined) return;
    try {
      setFacts(await source.facts());
    } catch {
      setFacts(null);
    }
    // The read is the check: the card of the versions says when it happened.
    setReadAtMs(Date.now());
    setRead(true);
  }, [source]);
  useEffect(() => {
    void reload();
  }, [reload, watch]);
  return { facts, reload, available: source !== undefined, loaded: source === undefined || read, readAtMs };
}
