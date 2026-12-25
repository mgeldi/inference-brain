// Apply: the edit action, the images switch, then the restart job, one after the other, each followed
// to its end. The page keeps no state about a job but its own phase: the end of a job is read from the
// store, so the same end is seen whatever is on screen. A refusal comes with the daemon's words and
// leaves what was chosen where it is, so that it can be tried again or changed. Switching images on
// is the one step that can take long: it fetches the picture reader when it is missing, and the page
// says so while the bytes come.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type { JobId } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';
import { useRunAction } from '../models/jobs';
import { useStartModel } from '../preflight/PreflightProvider';
import { DEFAULT_PRESET } from '../preflight/startFlow';
import { isRunning } from './restart';
import { applyChanges, type ApplyInput } from './applyChanges';
import type { VisionFailure } from './saveChanges';

export type { ApplyInput } from './applyChanges';

export type Phase =
  | { readonly kind: 'idle' }
  | { readonly kind: 'saving' }
  /** The picture reader is being looked for or comes down: `done` of `total` bytes, `total` `null` until the job says how many. */
  | { readonly kind: 'fetching'; readonly done: number; readonly total: number | null }
  | { readonly kind: 'restarting' }
  /** The edit was refused: nothing was saved. */
  | { readonly kind: 'save-failed'; readonly words: string }
  /**
   * The images switch did not go through, for `failure`; it stays staged. `applied`: the other changes
   * were saved (and the model restarted with them, when it runs), and the bar says so.
   */
  | { readonly kind: 'vision-failed'; readonly failure: Exclude<VisionFailure, 'cancelled'>; readonly applied: boolean }
  /** The edit is saved and the restart was refused: the settings are in the catalog, the model runs the old ones. */
  | { readonly kind: 'restart-failed'; readonly words: string };

export interface UseApply {
  readonly phase: Phase;
  readonly busy: boolean;
  /** Resolves true when the settings were saved (and the restart, when asked for, ended well). */
  readonly apply: (input: ApplyInput) => Promise<boolean>;
  readonly clear: () => void;
}

/** What the page remembers of a phase: the picture reader's job, whose progress the store has. */
export type Held = Exclude<Phase, { readonly kind: 'fetching' }> | { readonly kind: 'fetching'; readonly job: JobId | null; readonly total: number | null };

const IDLE: Held = { kind: 'idle' };

/** `onSaved` is told what was staged is in the catalog now; `keepImages` leaves the images switch staged. */
export function useApply(onSaved: (keepImages: boolean) => void): UseApply {
  const api = useApi();
  const run = useRunAction();
  const start = useStartModel();
  const store = useStore();
  const i18n = useI18n();
  const jobs = useAppState((state) => state.product?.jobs);
  const [held, setPhase] = useState<Held>(IDLE);
  const shown = useRef(false);
  useEffect(() => {
    shown.current = true;
    return () => {
      shown.current = false;
    };
  }, []);

  const phase = useMemo((): Phase => {
    if (held.kind !== 'fetching') return held;
    const job = jobs?.find((candidate) => candidate.id === held.job);
    // The job says how many bytes come once it has found the file; until then the size is what the page knew, or nothing.
    const total = job?.total_bytes !== null && job?.total_bytes !== undefined && job.total_bytes > 0 ? job.total_bytes : held.total;
    return { kind: 'fetching', done: job?.downloaded_bytes ?? 0, total };
  }, [held, jobs]);

  const apply = useCallback(
    (input: ApplyInput): Promise<boolean> =>
      applyChanges(
        {
          run,
          say: (next) => {
            setPhase(next);
            // The apply goes on when its page is left; a refusal the page can no longer show is a toast.
            if (shown.current || (next.kind !== 'save-failed' && next.kind !== 'restart-failed')) return;
            store.dispatch({
              kind: 'toast',
              toast: {
                kind: 'bad',
                title: next.kind === 'save-failed' ? 'modelDetail.bar.saveFailed' : 'modelDetail.bar.restartFailed',
                description: 'models.refused.reason',
                values: { words: next.words === '' ? i18n.t('modelDetail.bar.noReason') : next.words, reason: input.name },
              },
            });
          },
          saved: onSaved,
          restart: async (settled) => {
            const latest = await api.dashboard().catch(() => null);
            const current = store.getState();
            if (current.connection !== 'connected' || !isRunning(latest, input.key) || !isRunning(current.dashboard, input.key)) return { kind: 'unchanged' };
            return start({
              kind: 'restart_if_current',
              model: input.key,
              preset: latest?.status.preset ?? DEFAULT_PRESET,
              port: null,
              onRetrySettled: settled,
            });
          },
          toast: (kind) => {
            const name = input.name;
            store.dispatch({
              kind: 'toast',
              toast:
                kind === 'restarted'
                  ? { kind: 'good', title: 'modelDetail.applied.title', description: 'modelDetail.applied.body', values: { model: name } }
                  : {
                      kind: 'good',
                      title: kind === 'named' ? 'modelDetail.applied.named' : 'modelDetail.applied.saved',
                      description: kind === 'named' ? 'modelDetail.applied.namedBody' : 'modelDetail.applied.savedBody',
                      values: { model: name },
                    },
            });
          },
        },
        input,
      ),
    [api, run, start, store, onSaved, i18n],
  );

  // Every staged change clears the phase: one that is clear already stays the object it is, so nothing that reads it is drawn for it.
  const clear = useCallback(() => {
    setPhase((before) => (before.kind === 'idle' ? before : IDLE));
  }, []);
  const busy = phase.kind === 'saving' || phase.kind === 'fetching' || phase.kind === 'restarting';
  // One object while nothing of it changed: a section that reads `apply.busy` is not handed a new one for every step of a slider.
  return useMemo(() => ({ phase, busy, apply, clear }), [phase, busy, apply, clear]);
}
