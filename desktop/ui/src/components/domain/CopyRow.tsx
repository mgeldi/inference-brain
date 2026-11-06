import { Check, Copy } from 'lucide-react';

import { cn } from '../../lib/cn';
import { useCopyFeedback } from '../../lib/useCopyFeedback';
import { IconButton } from '../ui/Button';

interface CopyRowProps {
  readonly value: string;
  readonly copyLabel: string;
  readonly copiedLabel: string;
  readonly onCopy: (value: string) => Promise<void> | void;
  /** The whole value on as many lines as it needs, for a line that must be read in full (a command to add to a config). */
  readonly wrap?: boolean;
  /** The value is code: its own line breaks stand, and a long line breaks at a word. */
  readonly code?: boolean;
  readonly className?: string;
}

/** A literal in a field with a copy button: a command to run, a path (guided install steps). */
export function CopyRow({ value, copyLabel, copiedLabel, onCopy, wrap = false, code = false, className }: CopyRowProps) {
  const { copied, copy } = useCopyFeedback();
  return (
    <div
      className={cn(
        'flex min-w-0 flex-1 items-center gap-2 rounded-md border border-line-field bg-field pr-1 pl-2.5 font-mono text-code',
        code ? 'items-stretch py-1.5' : wrap ? 'min-h-(--ib-h-md) py-1' : 'h-(--ib-h-md)',
        className,
      )}
    >
      <span
        title={value}
        className={cn('min-w-0 flex-1', code ? 'overflow-x-auto whitespace-pre-wrap break-words [overflow-wrap:anywhere]' : wrap ? 'break-all' : 'truncate')}
      >
        {value}
      </span>
      <span aria-live="polite" className="sr-only">
        {copied ? copiedLabel : null}
      </span>
      <IconButton
        icon={copied ? Check : Copy}
        label={copyLabel}
        dense
        done={copied}
        onClick={() => {
          void copy(() => onCopy(value));
        }}
      />
    </div>
  );
}
