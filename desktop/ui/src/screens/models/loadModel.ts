// "Load" on a row: ask the daemon to start the model, show which rows are waiting for it, and say
// what a refusal said. The daemon refuses a start for reasons the window cannot know (the GPU is
// lent, the memory preflight, a lifecycle it does not own); its words reach a toast that stays
// until it is dismissed, never silence.
import { useCallback, useEffect, useRef, useState } from 'react';

import { useStore } from '../../app/AppContext';
import { engineMissing } from '../../app/setupUnderway';
import { useStartModel } from '../preflight/PreflightProvider';
import { DEFAULT_PRESET } from '../preflight/startFlow';

export { DEFAULT_PRESET };

export interface LoadModel {
  /** The keys whose start has been sent and has not ended. */
  readonly loading: ReadonlySet<string>;
  readonly load: (key: string) => Promise<void>;
}

export function useLoadModel(): LoadModel {
  const start = useStartModel();
  const store = useStore();
  const [loading, setLoading] = useState<ReadonlySet<string>>(new Set());
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const load = useCallback(
    async (key: string): Promise<void> => {
      setLoading((current) => new Set(current).add(key));
      // The memory check can refuse with its figures: the modal decides then, and there is nothing to say here.
      const outcome = await start({ kind: 'start', model: key, preset: DEFAULT_PRESET, port: null });
      if (mounted.current) {
        setLoading((current) => {
          const next = new Set(current);
          next.delete(key);
          return next;
        });
      }
      if (outcome.kind !== 'refused') return;
      const row = store.getState().dashboard?.models.models.find((candidate) => candidate.key === key);
      if (row !== undefined && engineMissing(row)) {
        // WIN-125: the daemon's sentence ("backend executable missing or not executable: C:\…") is for
        // the log; the person reads what is missing and where to set it up.
        store.dispatch({
          kind: 'toast',
          toast: {
            kind: 'bad',
            title: 'models.refused.title',
            description: 'models.refused.engine',
            values: { model: key },
            action: 'openEngines',
            modelKey: key,
          },
        });
        return;
      }
      // A file of the model's folder its engine needs is missing: the daemon's sentence names it in
      // English, for the log.
      const member = outcome.code === 'member_missing';
      store.dispatch({
        kind: 'toast',
        toast: {
          kind: 'bad',
          title: 'models.refused.title',
          description: member ? 'models.refused.member' : outcome.words === '' ? 'models.refused.none' : 'models.refused.reason',
          values: { model: key, reason: outcome.words },
          modelKey: key,
        },
      });
    },
    [start, store],
  );
  return { loading, load };
}
