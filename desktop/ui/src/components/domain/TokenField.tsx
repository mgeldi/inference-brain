import { Check, Copy, Eye, EyeOff } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';

import { cn } from '../../lib/cn';
import { useCopyFeedback } from '../../lib/useCopyFeedback';
import { useWindowHidden } from '../../lib/windowState';
import { IconButton } from '../ui/Button';
import { KeyValueRow } from './KeyValueRow';

/** A revealed token is shown for this long, then masked again (AD-3, "the token door"). */
export const REVEAL_MS = 30_000;

interface TokenFieldProps {
  readonly label: string;
  /** Prefix, sixteen bullets and the last four characters, built by the shell: never the token itself. */
  readonly mask: string;
  /** Asks the shell for the token to show. The value is held in this component's state only. */
  readonly onReveal: () => Promise<string>;
  /** The shell copies the real token; the webview never reads it for copying. */
  readonly onCopy: () => Promise<void> | void;
  readonly showLabel: string;
  readonly hideLabel: string;
  readonly copyLabel: string;
  readonly copiedLabel: string;
  readonly dim?: boolean;
  /**
   * A field with its buttons instead of a labelled row (the Settings screen puts the key beside a
   * "Generate new" button): the label then names the group, and `maskedLabel` is what a screen
   * reader hears for the bullets.
   */
  readonly compact?: boolean;
  readonly maskedLabel?: string;
  /** For tests: how long a reveal lasts. */
  readonly revealMs?: number;
}

/**
 * A key-value row whose value is masked. Reveal is a pressed toggle (`eye` and `eye-off`). The
 * revealed value lives in component state only, never in a store, a URL or a log; it is masked
 * again after 30 s, when the window hides and when the row unmounts. Copy always copies the real
 * token, masked or not, and the component never sees it.
 */
export function TokenField({
  label,
  mask,
  onReveal,
  onCopy,
  showLabel,
  hideLabel,
  copyLabel,
  copiedLabel,
  dim,
  compact = false,
  maskedLabel,
  revealMs = REVEAL_MS,
}: TokenFieldProps) {
  const [revealed, setRevealed] = useState<string | null>(null);
  const { copied, copy } = useCopyFeedback();
  const timer = useRef<number | null>(null);
  const hidden = useWindowHidden();

  const remask = useCallback(() => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    setRevealed(null);
  }, []);

  useEffect(() => remask, [remask]);
  useEffect(() => {
    if (hidden) remask();
  }, [hidden, remask]);

  const toggle = () => {
    if (revealed !== null) {
      remask();
      return;
    }
    onReveal().then(
      (token) => {
        setRevealed(token);
        timer.current = window.setTimeout(remask, revealMs);
      },
      // The shell reports why a reveal failed; the field stays masked.
      () => undefined,
    );
  };

  if (compact) {
    return (
      <div
        role="group"
        aria-label={label}
        className={cn(
          'flex min-h-(--ib-h-md) w-full min-w-0 items-center gap-0.5 rounded-md border border-line-field bg-field py-0.5 pr-1 pl-2.5',
          revealed === null ? 'max-w-[21.25rem]' : 'max-w-[34rem]',
        )}
      >
        {revealed === null ? (
          <>
            <span aria-hidden="true" className="min-w-0 flex-1 truncate font-mono text-code text-fg-2">
              {mask}
            </span>
            <span className="sr-only">{maskedLabel}</span>
          </>
        ) : (
          <span className="min-w-0 flex-1 font-mono text-code break-all text-fg select-all">{revealed}</span>
        )}
        <span aria-live="polite" className={cn('mr-1 text-xs font-medium text-good-fg', !copied && 'sr-only')}>
          {copied ? copiedLabel : null}
        </span>
        <IconButton
          dense
          icon={revealed === null ? Eye : EyeOff}
          label={revealed === null ? showLabel : hideLabel}
          pressed={revealed !== null}
          onClick={toggle}
        />
        <IconButton
          dense
          icon={copied ? Check : Copy}
          label={copyLabel}
          done={copied}
          onClick={() => {
            void copy(onCopy);
          }}
        />
      </div>
    );
  }

  return (
    <KeyValueRow
      label={label}
      value={mask}
      valueSlot={revealed ?? mask}
      dim={dim}
      copyLabel={copyLabel}
      copiedLabel={copiedLabel}
      onCopy={onCopy}
      actions={
        <IconButton
          icon={revealed === null ? Eye : EyeOff}
          label={revealed === null ? showLabel : hideLabel}
          pressed={revealed !== null}
          onClick={toggle}
        />
      }
    />
  );
}
