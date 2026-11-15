// The first half of an apply: the edit of the row, then the images switch. The switch is a separate
// action (`set_vision`), sent after the edit, because "on" is the one step that can take long: it fetches
// the picture reader when it is missing, and the page says so while the bytes come. Pure of React, so
// that a test follows the order and the phases with a fake `run`. A refusal ends it with the phase that
// says which step it was; nothing after it is sent.
import type { JobId, JsonValue, ProductAction } from '../../api';
import { errorCodeOf } from '../models/addModel';
import type { Outcome } from '../models/jobs';
import type { Held } from './useApply';

/** The refusals of the images switch the page words itself (`error_code` of the job's result). */
export const VISION_REFUSALS = ['no_projector_found', 'vision_encoder_missing'] as const;
export type VisionRefusal = (typeof VISION_REFUSALS)[number];

/** The images switch of an apply: on or off, the reader file the person chose, and the size it fetches. */
export interface VisionStep {
  readonly on: boolean;
  readonly file?: string;
  /** Switching on fetches a reader of this many bytes; `null` when it fetches nothing the page knows of. */
  readonly fetch: number | null;
}

export type Run = (action: ProductAction, started?: (job: JobId) => void) => Promise<Outcome>;

export interface SaveInput {
  readonly key: string;
  readonly fields: JsonValue;
  readonly vision: VisionStep | null;
}

/** Whether an edit has anything to write: an apply of the images switch alone has no fields. */
function writes(fields: JsonValue): boolean {
  return typeof fields === 'object' && fields !== null && !Array.isArray(fields) && Object.keys(fields).length > 0;
}

function refusalOf(result: unknown): VisionRefusal | null {
  const code = errorCodeOf(result);
  return VISION_REFUSALS.find((known) => known === code) ?? null;
}

/** Sends the edit and then the images switch, telling `say` where it is; true when both went through. */
export async function saveChanges(run: Run, say: (held: Held) => void, { key, fields, vision }: SaveInput): Promise<boolean> {
  say({ kind: 'saving' });
  if (writes(fields)) {
    const saved = await run({ action: 'edit_model', key, fields });
    if (!saved.ok) {
      say({ kind: 'save-failed', words: saved.words });
      return false;
    }
  }
  if (vision === null) return true;
  const fetch = vision.on ? vision.fetch : null;
  if (fetch !== null) say({ kind: 'fetching', job: null, total: fetch });
  const action: ProductAction = { action: 'set_vision', key, on: vision.on, ...(vision.file === undefined ? {} : { file: vision.file }) };
  const switched = await run(action, (job) => {
    if (fetch !== null) say({ kind: 'fetching', job, total: fetch });
  });
  if (switched.ok) return true;
  say({ kind: 'vision-failed', code: refusalOf(switched.result) });
  return false;
}
