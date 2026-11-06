// The optional Hugging Face token of the panel. It is write-only: the field takes a value, sends it
// through the `store_credential` action (the keyring, the way Settings stores any credential) and
// is empty again before the answer comes. Nothing reads the value back, so there is nothing to
// show: the panel can say that a token was saved in this session, never what it is or whether one
// was stored before. The Rust side reads it when it asks the hub, and sends it to the hub's own
// host only.
import { useCallback, useEffect, useRef, useState } from 'react';

import { HF_TOKEN_CREDENTIAL } from '../../api/huggingface';
import { useRunAction } from '../models/jobs';

/** What the token field says about the last thing that was tried. */
export type TokenMessage =
  | { readonly kind: 'empty' }
  | { readonly kind: 'saved' }
  | { readonly kind: 'failed'; readonly words: string };

export interface HubToken {
  /** The field is showing. */
  readonly open: boolean;
  readonly setOpen: (open: boolean) => void;
  readonly value: string;
  readonly setValue: (value: string) => void;
  readonly busy: boolean;
  readonly message: TokenMessage | null;
  readonly save: () => void;
}

export function useHubToken(): HubToken {
  const run = useRunAction();
  const [open, setOpen] = useState(false);
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<TokenMessage | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const save = useCallback((): void => {
    const sent = value.trim();
    if (sent === '') {
      setMessage({ kind: 'empty' });
      return;
    }
    // The value leaves the field now, whatever the answer: it is never shown again.
    setValue('');
    setBusy(true);
    setMessage(null);
    void run({ action: 'store_credential', name: HF_TOKEN_CREDENTIAL, value: sent }).then((outcome) => {
      if (!mounted.current) return;
      setBusy(false);
      setMessage(outcome.ok ? { kind: 'saved' } : { kind: 'failed', words: outcome.words });
    });
  }, [value, run]);

  return { open, setOpen, value, setValue, busy, message, save };
}
