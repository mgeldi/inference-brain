// An apply from the first save to its end, as steps over what the page lends it: the edit, the images
// switch (`saveChanges.ts`), and the restart a running model needs. Pure of React, so that a test
// follows the order with fakes. When the images switch fails after the edit was written, the edit
// is saved all the same, so it takes effect as it would have, restart included, and the page says that
// the switch is the one thing not applied, with why; the switch stays staged, to be tried again.
import type { JsonValue } from '../../api';
import type { SettledStart, StartResult } from '../preflight/startFlow';
import { saveChanges, type Run, type VisionStep } from './saveChanges';
import type { Held } from './useApply';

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

/** What the apply asks of the page. */
export interface Steps {
  readonly run: Run;
  /** Tells the page where the apply is. */
  readonly say: (held: Held) => void;
  /** What was staged is in the catalog now: the page reads it back. `keepImages` leaves the images switch staged. */
  readonly saved: (keepImages: boolean) => void;
  /** A retry from the memory-check dialog reports whether the edited model was still running. */
  readonly restart: (settled: (result: SettledStart) => void) => Promise<StartResult>;
  /** The toast of an apply that took effect. */
  readonly toast: (kind: 'named' | 'saved' | 'restarted') => void;
}

/** Resolves true when everything asked for was saved and, when asked for, restarted. */
export async function applyChanges({ run, say, saved, restart, toast }: Steps, { key, fields, restart: restarts, nameOnly = false, vision = null }: ApplyInput): Promise<boolean> {
  const first = await saveChanges(run, say, { key, fields, vision });
  if (first.kind === 'refused') return false;
  const failure = first.kind === 'partly' ? first.failure : null;
  saved(failure !== null);
  // The end of an apply: the page is idle, or, when the images switch did not go through, says so where
  // the person reads it. A cancel says nothing.
  const end = (): void => {
    say(failure === null || failure === 'cancelled' ? { kind: 'idle' } : { kind: 'vision-failed', failure, applied: true });
  };
  if (!restarts) {
    end();
    toast(nameOnly ? 'named' : 'saved');
    return failure === null;
  }
  say({ kind: 'restarting' });
  // The memory check can refuse the restart with its figures: the settings are saved, and the modal
  // decides how to start (its way out ends here too); until it does, the page says what happened.
  const settled = (result: SettledStart): void => {
    if (result.kind === 'fallback') {
      say({ kind: 'restart-failed', words: result.words });
      return;
    }
    end();
    toast(result.kind === 'started' ? 'restarted' : 'saved');
  };
  const result = await restart(settled);
  if (result.kind === 'refused' || result.kind === 'blocked') {
    say({ kind: 'restart-failed', words: result.words });
    return false;
  }
  settled(result);
  return result.kind !== 'fallback' && failure === null;
}
