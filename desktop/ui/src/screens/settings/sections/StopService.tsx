// "Stop the service": the background service and every model it runs stop, and the window stays. The
// button asks first, in a dialog that says what stops; the daemon's refusal (a window opened to attach
// only, a service that will not stop) is said inside the dialog, which stays open. When it has stopped,
// the window says so (the service was stopped on purpose) and goes to the start page, whose view of a
// service that does not answer holds the way to start it again.
import { PowerOff } from 'lucide-react';
import { useRef, useState } from 'react';
import { useNavigate } from 'react-router';

import { Button } from '../../../components/ui/Button';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../../components/ui/Dialog';
import { FieldMessage } from '../../../components/ui/Field';
import { useAppState, useStore } from '../../../app/AppContext';
import { HOME } from '../../../app/routes';
import { useI18n } from '../../../i18n/react';
import { descriptionId, SetRow } from '../layout';
import { stopAction, stopOffered } from '../stopService';
import { useRunAction } from '../useAction';

/** Stopping waits for the models to give their memory back: longer than a setting's write. */
const STOP_WAIT_MS = 180_000;

interface StopDialogProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly onStopped: () => void;
  /** Where focus goes when the dialog closes without a stop: the button that opened it (the dialog has no trigger of its own). */
  readonly onCloseAutoFocus: (event: Event) => void;
}

function StopDialog({ open, onOpenChange, onStopped, onCloseAutoFocus }: StopDialogProps) {
  const { t } = useI18n();
  const run = useRunAction();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const stop = (): void => {
    setBusy(true);
    setFailure(null);
    void run(stopAction(), STOP_WAIT_MS).then((outcome) => {
      setBusy(false);
      if (outcome.ok) {
        onOpenChange(false);
        onStopped();
        return;
      }
      setFailure(
        outcome.message === null || outcome.message === ''
          ? t('settings.connection.stop.failedNone')
          : t('settings.connection.stop.failed', { reason: outcome.message }),
      );
    });
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (busy) return;
        if (!next) setFailure(null);
        onOpenChange(next);
      }}
    >
      <DialogContent
        title={t('settings.connection.stop.dialogTitle')}
        description={t('settings.connection.stop.dialogBody')}
        closeLabel={t('settings.connection.stop.close')}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        {failure === null ? (
          <div className="h-4" />
        ) : (
          <DialogBody className="pt-3 pb-4">
            <FieldMessage tone="error">{failure}</FieldMessage>
          </DialogBody>
        )}
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost" disabled={busy}>
              {t('settings.connection.stop.cancel')}
            </Button>
          </DialogClose>
          <Button variant="danger" busy={busy} disabled={busy} onClick={stop}>
            {t('settings.connection.stop.confirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function StopService() {
  const { t } = useI18n();
  const store = useStore();
  const navigate = useNavigate();
  const connection = useAppState((state) => state.connection);
  const [asking, setAsking] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const offered = stopOffered(connection);
  return (
    <>
      <SetRow id="connection-stop" label={t('settings.connection.stop.title')} description={t('settings.connection.stop.hint')}>
        {offered ? null : <span className="text-xs text-fg-3">{t('settings.connection.stop.notRunning')}</span>}
        <Button
          ref={button}
          variant="danger"
          icon={PowerOff}
          disabled={!offered}
          aria-describedby={descriptionId('connection-stop')}
          onClick={() => {
            setAsking(true);
          }}
        >
          {t('settings.connection.stop.action')}
        </Button>
      </SetRow>
      <StopDialog
        open={asking}
        onOpenChange={setAsking}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          button.current?.focus();
        }}
        onStopped={() => {
          // The person stopped it on purpose: the start page then says so, and offers to start it again.
          store.dispatch({ kind: 'notice', notice: { kind: 'daemon_stopped_by_user' } });
          void navigate(HOME.path);
        }}
      />
    </>
  );
}
