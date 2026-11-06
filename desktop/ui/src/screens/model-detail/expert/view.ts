// What the rows of the Expert view read and write, in one object: the preview with the staged
// values in place, the gate of each row, the facts of the file, and how to stage an edit. Built once
// per render by the section; the rows draw it and own nothing.
import type { ProfileFacts } from '../../../api/expert';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import type { ModelDetail } from '../useModelDetail';
import { ROW_KNOBS, rowGate, withStaged, type RowGate, type RowId } from './profile';

export interface ExpertView {
  readonly detail: ModelDetail;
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

export function viewOf(detail: ModelDetail, facts: ProfileFacts | null, factsKnown: boolean): ExpertView {
  return {
    detail,
    preview: withStaged(detail.shown, detail.staged.expert),
    facts,
    factsKnown,
    busy: detail.apply.busy,
    gate: (row) => rowGate(detail.gated, ROW_KNOBS[row]),
    stage: detail.setExpert,
  };
}
