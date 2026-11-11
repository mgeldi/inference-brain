import type { LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from './Icon';

interface EmptyStateProps {
  readonly icon: LucideIcon;
  readonly title: string;
  /** One sentence: what appears here and why it is useful. */
  readonly description: string;
  /** One primary action and at most one ghost action. */
  readonly actions?: ReactNode;
  readonly className?: string;
}

/** A page-level empty state: centred, max 440 px. */
export function EmptyState({ icon, title, description, actions, className }: EmptyStateProps) {
  return (
    <div className={cn('grid min-h-[300px] place-items-center text-center', className)}>
      <div className="grid max-w-[440px] justify-items-center gap-1.5">
        <span className="inline-flex text-fg-3">
          <Icon icon={icon} size={20} />
        </span>
        <h3 className="mt-2 mb-0 text-lg font-semibold">{title}</h3>
        <p className="mb-2.5 text-fg-2">{description}</p>
        {actions === undefined ? null : <div className="flex flex-wrap items-center justify-center gap-2.5">{actions}</div>}
      </div>
    </div>
  );
}

/** An empty card, chart or feed keeps its frame and says in one `fg-3` sentence why there is no data. The sentence sits on the card's own surface, so a gridline behind a chart does not run through it. */
export function InlineEmpty({ children, className }: { readonly children: ReactNode; readonly className?: string }) {
  return (
    <p className={cn('m-0 grid place-items-center text-center text-fg-3', className)}>
      <span className="rounded-sm bg-surface px-2">{children}</span>
    </p>
  );
}
