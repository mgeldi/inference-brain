import { Info } from 'lucide-react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from './Icon';

interface NoteProps {
  /** The lead sentence, 500 `fg-2`. */
  readonly lead?: ReactNode;
  readonly children: ReactNode;
  readonly className?: string;
}

/** `info` 14 in `fg-3` and 12 / 18 text. No box, no stripe. */
export function Note({ lead, children, className }: NoteProps) {
  return (
    <p className={cn('m-0 flex gap-2 text-xs text-fg-3', className)}>
      <Icon icon={Info} size={14} className="mt-0.5" />
      <span>
        {lead === undefined ? null : <b className="font-medium text-fg-2">{lead} </b>}
        {children}
      </span>
    </p>
  );
}
