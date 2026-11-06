import { Check, Copy } from 'lucide-react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { useCopyFeedback } from '../../lib/useCopyFeedback';
import { IconButton } from '../ui/Button';

interface KeyValueRowProps {
  /** The label, 13 `fg-2`. */
  readonly label: string;
  /** The value, a literal in Geist Mono; truncated with an ellipsis, the full value on hover. */
  readonly value: string;
  /** Not serving: the value dims to `fg-3` but stays copyable. */
  readonly dim?: boolean;
  /** Name of the copy button ("Copy address"). */
  readonly copyLabel: string;
  /** The word announced and shown after a copy ("Copied"). */
  readonly copiedLabel: string;
  /** Does the copying. The row shows the confirmation when it did not throw. */
  readonly onCopy: (value: string) => Promise<void> | void;
  /** More actions before the copy button (the reveal toggle of a token). */
  readonly actions?: ReactNode;
  /** `false` leaves the copy button out: the value is a sentence, not a literal (a model that is not loaded yet). */
  readonly copyable?: boolean;
  /** Replaces the plain value (a masked token). */
  readonly valueSlot?: ReactNode;
  /** The hover text of the value cell: with a `valueSlot` there is no plain value to show, and a
   *  slot that cuts a literal short (the first of a served list) names the whole of it. */
  readonly valueTitle?: string;
  readonly className?: string;
}

/**
 * A key-value row with copy: grid `112px | 1fr | auto`, 44 px. Copy swaps its icon to a green check
 * for 1.4 s, shows the word beside it and announces it politely; no toast for a copy.
 */
export function KeyValueRow({
  label,
  value,
  dim = false,
  copyLabel,
  copiedLabel,
  onCopy,
  actions,
  copyable = true,
  valueSlot,
  valueTitle,
  className,
}: KeyValueRowProps) {
  const { copied, copy } = useCopyFeedback();
  return (
    <div
      className={cn(
        'grid h-(--ib-row-kv) grid-cols-[minmax(112px,auto)_minmax(0,1fr)_auto] items-center gap-3 border-t border-line pr-2 pl-4 transition-colors duration-(--ib-duration-fast) first:border-t-0 hover:bg-hover',
        className,
      )}
    >
      <span className="text-fg-2">{label}</span>
      <span
        title={valueTitle ?? (valueSlot === undefined ? value : undefined)}
        className={cn('truncate font-mono text-code', dim && 'text-fg-3')}
      >
        {valueSlot ?? value}
      </span>
      <span className="flex items-center gap-0.5">
        {actions}
        {copyable ? (
          <>
            <span aria-live="polite" className={cn('mr-1 text-xs font-medium text-good-fg', !copied && 'sr-only')}>
              {copied ? copiedLabel : null}
            </span>
            <IconButton
              icon={copied ? Check : Copy}
              label={copyLabel}
              done={copied}
              onClick={() => {
                void copy(() => onCopy(value));
              }}
            />
          </>
        ) : null}
      </span>
    </div>
  );
}
