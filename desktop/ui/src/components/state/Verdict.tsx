import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { StateGlyph } from './StateGlyph';

export type VerdictState = 'ready' | 'half' | 'failed' | 'unknown';

interface VerdictProps {
  readonly state: VerdictState;
  /** The fit statement in words ("Fits on the GPU"). */
  readonly statement: string;
  /** The measure on the right ("3.9 GB to spare"). */
  readonly meta?: ReactNode;
  /** Lets the measure wrap under the statement where the space is narrow (a side rail), instead of running past the box. */
  readonly wrapMeta?: boolean;
  readonly className?: string;
}

/** The estimate's verdict: a glyph, one sentence in words, and the number that backs it. */
export function Verdict({ state, statement, meta, wrapMeta = false, className }: VerdictProps) {
  return (
    <div className={cn('flex items-center gap-2 rounded-lg border border-line bg-surface px-3 py-2.5', wrapMeta && 'flex-wrap', className)}>
      <StateGlyph name={state === 'unknown' ? 'none' : state} />
      <b className={cn('font-medium', state === 'failed' && 'text-bad-fg')}>{statement}</b>
      {meta === undefined ? null : (
        <span className={cn('ml-auto text-fg-3 tabular-nums', wrapMeta ? 'text-right' : 'whitespace-nowrap')}>{meta}</span>
      )}
    </div>
  );
}
