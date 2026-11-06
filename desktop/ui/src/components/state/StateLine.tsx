import type { ReactNode } from 'react';
import { Fragment } from 'react';

import { cn } from '../../lib/cn';
import { StateGlyph } from './StateGlyph';
import type { GlyphName } from './glyphs';

interface StateLineProps {
  readonly state: GlyphName;
  readonly label: string;
  /** Up to three facts, separated by 3 px dots; the whole line wraps as one. */
  readonly facts?: readonly ReactNode[];
  readonly progress?: number;
  readonly className?: string;
}

/** The status line of a page head: glyph and state label in `fg` 500, then the facts in `fg-2`. */
export function StateLine({ state, label, facts = [], progress, className }: StateLineProps) {
  return (
    <p className={cn('m-0 flex flex-wrap items-center gap-2 text-fg-2', className)}>
      <span className="flex items-center gap-1.5 font-medium text-fg">
        <StateGlyph name={state} progress={progress} />
        {label}
      </span>
      {facts.map((fact, index) => (
        // The facts are a fixed list for one render; their position is their identity.
        <Fragment key={index}>
          <span aria-hidden="true" className="size-[3px] rounded-full bg-fg-3" />
          <span>{fact}</span>
        </Fragment>
      ))}
    </p>
  );
}
