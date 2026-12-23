// The first half of an apply: the edit of the row, then the images switch. The switch is a separate
// action (`set_vision`), sent after the edit, because "on" is the one step that can take long: it looks
// for the picture reader and fetches it when it is missing, and the page says so while it does. Pure of
// React, so that a test follows the order and the phases with a fake `run`. An edit that is refused ends
// it with the phase that says so, and the switch is not sent; a switch that fails after the edit was
// written leaves the edit saved, and says which way the switch failed (`Saved`).
import type { JobId, JsonValue, ProductAction } from '../../api';
import { errorCodeOf } from '../models/addModel';
import type { Outcome } from '../models/jobs';
import type { Held } from './useApply';

/** The refusals of the images switch the page words itself (`error_code` of the job's result). */
export const VISION_REFUSALS = ['no_projector_found', 'vision_encoder_missing', 'vision_engine_too_old'] as const;
export type VisionRefusal = (typeof VISION_REFUSALS)[number];

/**
 * Why the images switch did not go through: a refusal the page words, a download that failed, a cancel
 * (the person's own act, which says nothing), or any other failure (the product's general words).
 */
export type VisionFailure = VisionRefusal | 'download' | 'cancelled' | 'error';

/** The stages of a job in which the picture reader's file is on its way: a failure there is a failed download. */
const DOWNLOADING: readonly NonNullable<Outcome['stage']>[] = ['downloading', 'verifying', 'publishing'];

/** The images switch of an apply: on or off, the reader file the person chose, and what "on" has to bring. */
export interface VisionStep {
  readonly on: boolean;
  readonly file?: string;
  /** Switching on fetches a reader of this many bytes; `null` when it fetches nothing the page knows of. */
  readonly fetch: number | null;
  /** Switching on looks for a reader nobody has named yet (its size is not known): the page says so until bytes come. */
  readonly looks: boolean;
}

export type Run = (action: ProductAction, started?: (job: JobId) => void) => Promise<Outcome>;

export interface SaveInput {
  readonly key: string;
  readonly fields: JsonValue;
  readonly vision: VisionStep | null;
}

/**
 * How the first half ended. `refused`: nothing was saved (the phase says why), or only the switch was
 * asked for and it failed. `done`: everything asked for is saved. `partly`: the edit is saved and the
 * switch is not, for `failure`; the rest of the apply goes on, and the caller says it.
 */
export type Saved = { readonly kind: 'refused' } | { readonly kind: 'done' } | { readonly kind: 'partly'; readonly failure: VisionFailure };

/** Whether an edit has anything to write: an apply of the images switch alone has no fields. */
function writes(fields: JsonValue): boolean {
  return typeof fields === 'object' && fields !== null && !Array.isArray(fields) && Object.keys(fields).length > 0;
}

/** How a failed `set_vision` job failed. */
function failureOf(outcome: Outcome, on: boolean): VisionFailure {
  if (outcome.status === 'cancelled') return 'cancelled';
  const code = errorCodeOf(outcome.result);
  const refusal = VISION_REFUSALS.find((known) => known === code);
  if (refusal !== undefined) return refusal;
  return on && outcome.stage !== undefined && DOWNLOADING.includes(outcome.stage) ? 'download' : 'error';
}

/** Sends the edit and then the images switch, telling `say` where it is. */
export async function saveChanges(run: Run, say: (held: Held) => void, { key, fields, vision }: SaveInput): Promise<Saved> {
  say({ kind: 'saving' });
  const edited = writes(fields);
  if (edited) {
    const saved = await run({ action: 'edit_model', key, fields });
    if (!saved.ok) {
      say({ kind: 'save-failed', words: saved.words });
      return { kind: 'refused' };
    }
  }
  if (vision === null) return { kind: 'done' };
  const coming = vision.on && (vision.fetch !== null || vision.looks);
  if (coming) say({ kind: 'fetching', job: null, total: vision.fetch });
  const action: ProductAction = { action: 'set_vision', key, on: vision.on, ...(vision.file === undefined ? {} : { file: vision.file }) };
  const switched = await run(action, (job) => {
    if (coming) say({ kind: 'fetching', job, total: vision.fetch });
  });
  if (switched.ok) return { kind: 'done' };
  const failure = failureOf(switched, vision.on);
  // Only the switch was asked for: nothing was applied, and the page says why, or nothing for a cancel.
  if (!edited) {
    say(failure === 'cancelled' ? { kind: 'idle' } : { kind: 'vision-failed', failure, applied: false });
    return { kind: 'refused' };
  }
  return { kind: 'partly', failure };
}
