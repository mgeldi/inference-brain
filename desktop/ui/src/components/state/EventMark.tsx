// The icon of an event row, in the two cards that list events (Activity's events and the start page's
// "Recent"): a warning triangle, an error mark, an info mark, or one of the drawn state glyphs. The
// meaning chooses the mark — a start is the green check, a fact that needs no action is the info mark,
// the moon stands for sleeping and waking only — and nothing here turns: a listed event has finished.
import { CircleAlert, Info, TriangleAlert } from 'lucide-react';

import type { EventIcon } from '../../app/eventWords';
import { cn } from '../../lib/cn';
import { Icon } from '../ui/Icon';
import { StateGlyph } from './StateGlyph';

interface EventMarkProps {
  readonly icon: EventIcon;
  readonly className?: string;
}

/** The mark of one event row. */
export function EventMark({ icon, className }: EventMarkProps) {
  if (icon === 'warn') return <Icon icon={TriangleAlert} className={cn('mt-0.5 text-warn', className)} />;
  if (icon === 'error') return <Icon icon={CircleAlert} className={cn('mt-0.5 text-bad', className)} />;
  if (icon === 'info') return <Icon icon={Info} className={cn('mt-0.5 text-fg-3', className)} />;
  return <StateGlyph name={icon} className={cn('mt-0.5', className)} />;
}
