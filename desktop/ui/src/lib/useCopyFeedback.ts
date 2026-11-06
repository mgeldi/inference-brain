import { useCallback, useEffect, useRef, useState } from 'react';

/** How long the check stays in place of the copy icon: `--ib-hold-copied` in tokens.css. */
export const COPIED_HOLD_MS = 1400;

export interface CopyFeedback {
  /** True for COPIED_HOLD_MS after a copy went through. */
  readonly copied: boolean;
  /** Runs `action`; shows the confirmation only when it did not throw. */
  readonly copy: (action: () => Promise<void> | void) => Promise<void>;
}

/** The confirmation of a copy button: icon swap, and the text a polite live region announces. */
export function useCopyFeedback(holdMs: number = COPIED_HOLD_MS): CopyFeedback {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );

  const copy = useCallback(
    async (action: () => Promise<void> | void) => {
      try {
        await action();
      } catch {
        // A failed copy shows no confirmation; the caller's own error path reports it.
        return;
      }
      if (timer.current !== null) window.clearTimeout(timer.current);
      setCopied(true);
      timer.current = window.setTimeout(() => {
        setCopied(false);
      }, holdMs);
    },
    [holdMs],
  );

  return { copied, copy };
}
