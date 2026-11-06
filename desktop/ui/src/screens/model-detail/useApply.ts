// Apply: the edit action, then the restart job, one after the other, each followed to its end. The
// page keeps no state about a job but its own phase: the end of a job is read from the store, so the
// same end is seen whatever is on screen. A refusal comes with the daemon's words and leaves what
// was chosen where it is, so that it can be tried again or changed.
import { useCallback, useState } from 'react';

import type { JsonValue } from '../../api';
import { useAppState, useStore } from '../../app/AppContext';
import { useRunAction } from '../models/jobs';
import { useStartModel } from '../preflight/PreflightProvider';
import { DEFAULT_PRESET } from '../preflight/startFlow';

export type Phase =
  | { readonly kind: 'idle' }
  | { readonly kind: 'saving' }
  | { readonly kind: 'restarting' }
  /** The edit was refused: nothing was saved. */
  | { readonly kind: 'save-failed'; readonly words: string }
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
}

export interface UseApply {
  readonly phase: Phase;
  readonly busy: boolean;
  /** Resolves true when the settings were saved (and the restart, when asked for, ended well). */
  readonly apply: (input: ApplyInput) => Promise<boolean>;
  readonly clear: () => void;
}

export function useApply(onSaved: () => void): UseApply {
  const run = useRunAction();
  const start = useStartModel();
  const store = useStore();
  const preset = useAppState((state) => state.dashboard?.status.preset ?? DEFAULT_PRESET);
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });

  const apply = useCallback(
    async ({ key, name, fields, restart, nameOnly = false }: ApplyInput): Promise<boolean> => {
      setPhase({ kind: 'saving' });
      const saved = await run({ action: 'edit_model', key, fields });
      if (!saved.ok) {
        setPhase({ kind: 'save-failed', words: saved.words });
        return false;
      }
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
  return { phase, busy: phase.kind === 'saving' || phase.kind === 'restarting', apply, clear };
}
