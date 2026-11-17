// What the rows of the Expert view read and write, in two objects: the one the typed rows read (the
// state of each knob, the gate of each row, the facts of the file, and how to stage an edit) and the
// one the rows that show the answer of the estimate read besides (the preview itself and the words
// of its refusal). Built by the section when one of them changes, not for a step of the memory
// slider (`settled.ts`); the rows draw it and own nothing.
//
// The typed rows are handed the first, and it is the same object while the knobs say what they said:
// the answer of the estimate for a memory moves the figures and the command, and no knob, so an
// answer draws the rows that show it (the raw arguments, the command) and none of the others.
import type { ProfileFacts } from '../../../api/expert';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import type { KnobsPreview } from '../knobs';
import type { Settled } from '../settled';
import { ROW_KNOBS, rowGate, type RowGate, type RowId } from './profile';

/**
 * The page's state the rows read besides the preview: the row, the images, the gate of each row, the
 * raw arguments, what stages and what is on its way. The rest of the page (what is changed and not
 * saved, whether the launch restarts) is not in the type, so a row cannot read it, and a change of it
 * leaves the rows as they were.
 */
export const ROWS_DETAIL = ['row', 'name', 'vision', 'gated', 'apply', 'setExpert', 'stageContext', 'stagedArgs', 'savedArgs', 'previewsArgs', 'setArgs'] as const satisfies readonly (keyof Settled)[];

export type RowsDetail = Pick<Settled, (typeof ROWS_DETAIL)[number]>;

/** What the typed rows of the profile read: the knobs of the preview, the gates, the facts. */
export interface RowsView {
  /** The page's state a row reads besides the preview: the row, the images. A step of the memory slider and the answer of its estimate change none of it. */
  readonly detail: RowsDetail;
  /** The preview's knobs with what is staged in place: the values the controls show. Without the memory's own (`movesWithMemory`), which the answer of the estimate moves. */
  readonly preview: KnobsPreview | null;
  readonly facts: ProfileFacts | null;
  /** The daemon can say what the facts are (even if it has not yet). */
  readonly factsKnown: boolean;
  /** An apply is on its way: nothing can be staged. */
  readonly busy: boolean;
  readonly gate: (row: RowId) => RowGate;
  readonly stage: (edits: readonly KnobEdit[]) => void;
}

/** What the rows that show the answer of the estimate read: the whole preview with what is staged in place, and the words of its refusal. */
export interface ExpertView extends Omit<RowsView, 'preview'> {
  readonly preview: ProfilePreview | null;
  /** The words of the last refusal of the preview (`''` when it said none), `null` while it was answered. */
  readonly error: string | null;
}

export function rowsViewOf(detail: RowsDetail, preview: KnobsPreview | null, facts: ProfileFacts | null, factsKnown: boolean): RowsView {
  return {
    detail,
    preview,
    facts,
    factsKnown,
    busy: detail.apply.busy,
    gate: (row) => rowGate(detail.gated, ROW_KNOBS[row]),
    stage: detail.setExpert,
  };
}

/** `rows` with the whole preview and the words of its refusal beside them. */
export function viewOf(rows: RowsView, preview: ProfilePreview | null, error: string | null): ExpertView {
  return { ...rows, preview, error };
}
