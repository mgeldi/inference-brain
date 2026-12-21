// The engine facts of the daemon (`api/engines.ts`), read when the page opens and again whenever the
// registered runtimes change; `null` when the daemon has none to give, which the screen draws from the
// product snapshot alone. A read that fails is the same as having none: the rows are still true. A
// check of the release feeds answers with facts of its own, which the screen takes as if they had
// been read (`apply`).
import { useCallback, useEffect, useState } from 'react';

import type { IbApi } from '../../api';
import type { EngineFacts } from '../../api/engines';

export interface Facts {
  readonly facts: EngineFacts | null;
  /** Reads them again (after a change, or when the person asks). */
  readonly reload: () => Promise<void>;
  /** Takes the facts a command answered with, as if they had just been read. */
  readonly apply: (facts: EngineFacts) => void;
  /** Whether the daemon can say anything of them at all. */
  readonly available: boolean;
  /** The first read is over (or there is nothing to read): the screen can draw without changing its mind. */
  readonly loaded: boolean;
}

/** `watch` changes whenever what the facts describe may have: the registered runtimes. */
export function useFacts(api: IbApi, watch: string): Facts {
  const [facts, setFacts] = useState<EngineFacts | null>(null);
  const [read, setRead] = useState(false);
  const source = api.engines;
  const reload = useCallback(async (): Promise<void> => {
    if (source === undefined) return;
    try {
      setFacts(await source.facts());
    } catch {
      setFacts(null);
    }
    setRead(true);
  }, [source]);
  const apply = useCallback((found: EngineFacts): void => {
    setFacts(found);
    setRead(true);
  }, []);
  useEffect(() => {
    void reload();
  }, [reload, watch]);
  return { facts, reload, apply, available: source !== undefined, loaded: source === undefined || read };
}
