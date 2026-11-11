import { Info, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from './Icon';

interface NoteProps {
  /** The lead sentence, 500 `fg-2`. */
  readonly lead?: ReactNode;
  readonly children: ReactNode;
  /** `warn` is a caution: a tinted block with a warning sign. */
  readonly tone?: 'info' | 'warn';
  readonly className?: string;
}

/** `info` 14 in `fg-3` and 12 / 18 text. No box, no stripe; only `warn` has a box, a `warn-soft` one. */
export function Note({ lead, children, tone = 'info', className }: NoteProps) {
  const warn = tone === 'warn';
  return (
    <p className={cn('m-0 flex gap-2 text-xs', warn ? 'rounded-lg bg-warn-soft px-3 py-2 text-fg-2' : 'text-fg-3', className)}>
      <Icon icon={warn ? TriangleAlert : Info} size={14} className={cn('mt-0.5', warn && 'text-warn-fg')} />
      <span>
        {lead === undefined ? null : <b className="font-medium text-fg-2">{lead} </b>}
        {children}
      </span>
    </p>
  );
}
