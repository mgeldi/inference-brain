import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

/**
 * A fact of the side panel: the label in `fg-2`, the value in Inter (a literal to copy has `KeyValueRow`).
 * A `token` value (a version, a figure) is never broken across lines: the label takes the space that is
 * left, and wraps in a language whose label is long, and the value keeps its own width.
 */
export function FactRow({
  label,
  children,
  className,
  token = false,
}: {
  readonly label: string;
  readonly children: ReactNode;
  readonly className?: string;
  readonly token?: boolean;
}) {
  return (
    <div
      className={cn(
        'grid min-h-(--ib-row-kv) items-center gap-3 border-t border-line px-4 py-2 first:border-t-0',
        token ? 'grid-cols-[minmax(0,1fr)_auto]' : 'grid-cols-[minmax(112px,auto)_minmax(0,1fr)]',
        className,
      )}
    >
      <span className="text-fg-2">{label}</span>
      <span className={token ? 'text-fg whitespace-nowrap' : 'min-w-0 text-fg [overflow-wrap:anywhere]'}>{children}</span>
    </div>
  );
}
