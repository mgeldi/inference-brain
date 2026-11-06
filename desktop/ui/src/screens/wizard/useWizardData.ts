// The three things the wizard reads or sends that are not in the stores: what the scan found, what
// the recipes suggest (and their fit on this machine), and the start of the chosen model. Each read
// is optional on the API (only the fixture answers them until the shell has the command), and each
// says what it could not do instead of staying empty.
import { useCallback, useEffect, useMemo, useState } from 'react';

import type { JobId } from '../../api';
import type { FoundInstall } from '../../api/setup';
import { useApi } from '../../app/AppContext';
import { useRunner } from '../engines/jobs';
import { DEFAULT_PRESET } from '../models/loadModel';

export type Scan =
  | { readonly state: 'loading' }
  /** The API has no scan: nothing was looked for. */
  | { readonly state: 'unavailable' }
  | { readonly state: 'failed' }
  | { readonly state: 'ready'; readonly installs: readonly FoundInstall[] };

/** The scan of this machine, once, when the wizard opens. */
export function useInstalls(): Scan {
  const slice = useApi().setup;
  const [scan, setScan] = useState<Scan>(slice === undefined ? { state: 'unavailable' } : { state: 'loading' });
  useEffect(() => {
    if (slice === undefined) return undefined;
    let current = true;
    slice.scan().then(
      (installs) => {
        if (current) setScan({ state: 'ready', installs });
      },
      () => {
        if (current) setScan({ state: 'failed' });
      },
    );
    return () => {
      current = false;
    };
  }, [slice]);
  return scan;
}

// The recipes themselves are read by every screen that shows one (`recipes/useRecipes.ts`); the
// wizard's name for them stays what its step says.
export { useRecipes as useSuggestions, type Suggestions } from '../recipes/useRecipes';

/** How a request to start a model went. */
export type Started = { readonly ok: true } | { readonly ok: false; readonly words: string };

export interface Starter {
  /** The job of the last start that was accepted: the daemon may still turn it down, in words. */
  readonly jobId: JobId | null;
  readonly start: (key: string) => Promise<Started>;
}

/**
 * Starts a model and keeps the job's id, so that the loading step can say what the daemon answered.
 * It does not wait for the model to be loaded: the dashboard says how far it is, and closing the
 * window changes nothing about it.
 */
export function useStarter(): Starter {
  const runner = useRunner();
  const [jobId, setJobId] = useState<JobId | null>(null);
  const start = useCallback(
    async (key: string): Promise<Started> => {
      const started = await runner.start({
        action: 'control',
        command: { action: 'start_model', model: key, preset: DEFAULT_PRESET, port: null },
      });
      if (typeof started !== 'string') return { ok: false, words: started.words };
      setJobId(started);
      return { ok: true };
    },
    [runner],
  );
  return useMemo(() => ({ jobId, start }), [jobId, start]);
}
