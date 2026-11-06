// The first way out of "does not fit": the largest memory below the one chosen that the card holds.
// The window does not work it out: it asks the preview for each stop, the largest first, and takes
// the first that is not a `nofit`. A model whose weights alone are over the card has no such stop.
import { useEffect, useState } from 'react';

import type { KnobEdit } from '../../api/preview';
import { useApi } from '../../app/AppContext';
import { KNOB } from './knobs';

export interface MemoryFixInput {
  readonly modelKey: string;
  /** Whether the verdict of what is staged is `nofit`. */
  readonly nofit: boolean;
  /** The memory staged now. */
  readonly context: number | null;
  /** Every stop of the slider, in order. */
  readonly stops: readonly number[];
  /** The staged edits but the memory. */
  readonly others: readonly KnobEdit[];
  readonly refreshKey: string;
}

/** The tokens to lower the memory to, or `null` when there is none (or none is needed). */
export function useMemoryFix({ modelKey, nofit, context, stops, others, refreshKey }: MemoryFixInput): number | null {
  const api = useApi();
  const [fix, setFix] = useState<number | null>(null);
  const signature = JSON.stringify(others);
  const stopsKey = stops.join(',');
  useEffect(() => {
    if (!nofit || context === null) {
      setFix(null);
      return undefined;
    }
    let stale = false;
    const lower = stops.filter((stop) => stop < context).reverse();
    const search = async (): Promise<number | null> => {
      for (const tokens of lower) {
        const edits: KnobEdit[] = [...others, { field: KNOB.context, value: String(tokens) }];
        const preview = await api.preview(modelKey, edits);
        if (stale) return null;
        if (preview.verdict.state === 'fits' || preview.verdict.state === 'tight') return tokens;
      }
      return null;
    };
    search().then(
      (found) => {
        if (!stale) setFix(found);
      },
      () => {
        if (!stale) setFix(null);
      },
    );
    return () => {
      stale = true;
    };
    // `others` and `stops` are read through their signatures, so a new array of the same content does not search again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, modelKey, nofit, context, signature, stopsKey, refreshKey]);
  return fix;
}
