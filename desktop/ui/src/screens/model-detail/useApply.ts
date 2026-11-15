// Apply: the edit action, the images switch, then the restart job, one after the other, each followed
// to its end. The page keeps no state about a job but its own phase: the end of a job is read from the
// store, so the same end is seen whatever is on screen. A refusal comes with the daemon's words and
// leaves what was chosen where it is, so that it can be tried again or changed. Switching images on
// is the one step that can take long: it fetches the picture reader when it is missing, and the page
// says so while the bytes come.
import { useCallback, useMemo, useState } from 'react';

import type { JobId, JsonValue } from '../../api';
import { useAppState, useStore } from '../../app/AppContext';
import { useRunAction } from '../models/jobs';
import { saveChanges, type VisionRefusal, type VisionStep } from './saveChanges';
import { useStartModel } from '../preflight/PreflightProvider';
import { DEFAULT_PRESET } from '../preflight/startFlow';

export type Phase =
  | { readonly kind: 'idle' }
  | { readonly kind: 'saving' }
  /** The picture reader comes down: `done` of `total` bytes. */
  | { readonly kind: 'fetching'; readonly done: number; readonly total: number }
  | { readonly kind: 'restarting' }
  /** The edit was refused: nothing was saved. */
  | { readonly kind: 'save-failed'; readonly words: string }
  /** The images switch was refused (`code`; `null` for any other failure): the other settings are saved, and the switch stays staged. */
  | { readonly kind: 'vision-failed'; readonly code: VisionRefusal | null }
  /** The edit is saved and the restart was refused: the settings are in the catalog, the model runs the old ones. */
  | { readonly kind: 'restart-failed'; readonly words: string };

export interface ApplyInput {
  readonly key: string;
  readonly name: string;
  readonly fields: JsonValue;
  /** Whether the model runs, so that the restart follows. */
  readonly restart: boolean;
  /** The save is a new name and nothing else: it is in use at once, so the toast says that and not "at the next start". */
  readonly nameOnly?: boolean;
  /** The images switch, which is sent after the edit; `null` leaves it as it is. */
  readonly vision?: VisionStep | null;
}

export interface UseApply {
  readonly phase: Phase;
  readonly busy: boolean;
  /** Resolves true when the settings were saved (and the restart, when asked for, ended well). */
  readonly apply: (input: ApplyInput) => Promise<boolean>;
  readonly clear: () => void;
}

/** What the page remembers of a phase: the picture reader's job, whose progress the store has. */
export type Held = Exclude<Phase, { readonly kind: 'fetching' }> | { readonly kind: 'fetching'; readonly job: JobId | null; readonly total: number };

export function useApply(onSaved: () => void): UseApply {
  const run = useRunAction();
  const start = useStartModel();
  const store = useStore();
  const preset = useAppState((state) => state.dashboard?.status.preset ?? DEFAULT_PRESET);
  const jobs = useAppState((state) => state.product?.jobs);
  const [held, setPhase] = useState<Held>({ kind: 'idle' });

  const phase = useMemo((): Phase => {
    if (held.kind !== 'fetching') return held;
    const job = jobs?.find((candidate) => candidate.id === held.job);
    return { kind: 'fetching', done: job?.downloaded_bytes ?? 0, total: job?.total_bytes ?? held.total };
  }, [held, jobs]);

  const apply = useCallback(
    async ({ key, name, fields, restart, nameOnly = false, vision = null }: ApplyInput): Promise<boolean> => {
      if (!(await saveChanges(run, setPhase, { key, fields, vision }))) return false;
      // What was staged is in the catalog now: the page reads it back.
      onSaved();
      if (!restart) {
        setPhase({ kind: 'idle' });
        store.dispatch({
          kind: 'toast',
          toast: {
            kind: 'good',
            title: nameOnly ? 'modelDetail.applied.named' : 'modelDetail.applied.saved',
            description: nameOnly ? 'modelDetail.applied.namedBody' : 'modelDetail.applied.savedBody',
            values: { model: name },
          },
        });
        return true;
      }
      setPhase({ kind: 'restarting' });
      const applied = (): void => {
        setPhase({ kind: 'idle' });
        store.dispatch({
          kind: 'toast',
          toast: { kind: 'good', title: 'modelDetail.applied.title', description: 'modelDetail.applied.body', values: { model: name } },
        });
      };
      // The memory check can refuse the restart with its figures: the settings are saved, and the modal
      // decides how to start (its way out ends here too); until it does, the page says what happened.
      const restarted = await start({ kind: 'restart', model: key, preset, port: null, onStarted: applied });
      if (restarted.kind !== 'started') {
        setPhase({ kind: 'restart-failed', words: restarted.words });
        return false;
      }
      applied();
      return true;
    },
    [run, start, store, onSaved, preset],
  );

  const clear = useCallback(() => {
    setPhase({ kind: 'idle' });
  }, []);
  return { phase, busy: phase.kind === 'saving' || phase.kind === 'fetching' || phase.kind === 'restarting', apply, clear };
}
