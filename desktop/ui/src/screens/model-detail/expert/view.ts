// What the rows of the Expert view read and write, in one object: the preview with the staged
// values in place, the gate of each row, the facts of the file, and how to stage an edit. Built by the
// section when one of them changes, not for a step of the memory slider (`settled.ts`); the rows draw
// it and own nothing.
import type { ProfileFacts } from '../../../api/expert';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import type { Settled } from '../settled';
import { ROW_KNOBS, rowGate, withStaged, type RowGate, type RowId } from './profile';

export interface ExpertView {
  /** The page's state a row reads besides the preview: the row, the prices, the images. A step of the memory slider changes none of it. */
  readonly detail: Settled;
  /** The preview with what is staged in place: the values the controls show. */
  readonly preview: ProfilePreview | null;
  readonly facts: ProfileFacts | null;
  /** The daemon can say what the facts are (even if it has not yet). */
  readonly factsKnown: boolean;
  /** An apply is on its way: nothing can be staged. */
  readonly busy: boolean;
  readonly gate: (row: RowId) => RowGate;
  readonly stage: (edits: readonly KnobEdit[]) => void;
}

export function viewOf(detail: Settled, expert: Readonly<Record<string, string>>, facts: ProfileFacts | null, factsKnown: boolean): ExpertView {
  return {
    detail,
    preview: withStaged(detail.shown, expert),
    facts,
    factsKnown,
    busy: detail.apply.busy,
    gate: (row) => rowGate(detail.gated, ROW_KNOBS[row]),
    stage: detail.setExpert,
  };
}
