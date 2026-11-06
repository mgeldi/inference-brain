import type { ComponentProps } from 'react';

import { cn } from '../../lib/cn';
import { StateGlyph } from './StateGlyph';
import type { GlyphName } from './glyphs';

interface StatusPillProps extends Omit<ComponentProps<'span'>, 'children'> {
  readonly state: GlyphName;
  /** The state's name from the catalog. */
  readonly label: string;
  readonly progress?: number;
}

/** The model state outside the page head: glyph 12 px and label. "Loaded" is a pill, never a green tag. */
export function StatusPill({ state, label, progress, className, ...rest }: StatusPillProps) {
  return (
    <span
      {...rest}
      className={cn(
        'inline-flex h-[22px] items-center gap-1.5 rounded-full border border-line-strong pr-2 pl-1.5 text-xs leading-4 font-medium whitespace-nowrap text-fg',
        className,
      )}
    >
      <StateGlyph name={state} size={12} progress={progress} />
      {label}
    </span>
  );
}
