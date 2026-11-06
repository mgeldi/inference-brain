// What a wizard step says when it has waited for the background service as long as it may
// (`waitLimit.ts`): the plain words, and one button, "Try again". The default retry starts the
// service (the same call as "Start again" on the start page); a step with its own way back (the
// loading step starts the model again) hands it in.
import { useRef, useState } from 'react';

import { useApi } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import type { MessageKey } from '../../i18n';
import { failureWords } from '../home/useHomeActions';

interface Props {
  /** The key of the sentence that says what is being waited for. */
  readonly words: MessageKey;
  /** Called once a retry was made, to begin the wait again. */
  readonly onRetried: () => void;
  /** Its own retry: the words of why it failed, or `null` when it went through. The default starts the service. */
  readonly retry?: () => Promise<string | null>;
}

export function WaitFailure({ words, onRetried, retry }: Props) {
  const { t, dynamic } = useI18n();
  const api = useApi();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const running = useRef(false);

  const press = (): void => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    setFailure(null);
    const attempt = retry ?? (() => api.daemon.start().then(() => null, (error: unknown) => failureWords(error, t('wizard.wait.startFailed'))));
    void attempt().then((failed) => {
      running.current = false;
      setBusy(false);
      if (failed === null) onRetried();
      else setFailure(failed === '' ? t('wizard.wait.startFailed') : failed);
    });
  };
  return (
    <div role="alert" className="mt-4 grid gap-2">
      <Note>{dynamic(words)}</Note>
      {failure === null ? null : <p className="m-0 text-xs text-bad-fg">{failure}</p>}
      <div>
        <Button size="sm" busy={busy} disabled={busy} onClick={press}>
          {busy ? t('wizard.wait.retrying') : t('wizard.wait.retry')}
        </Button>
      </div>
    </div>
  );
}
