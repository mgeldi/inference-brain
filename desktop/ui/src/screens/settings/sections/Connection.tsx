// Connection: the address an app is given and the key it sends. The key is masked until the person
// asks, revealed for 30 s through the shell's own door and copied by the shell without the window
// ever reading it; a new one is generated after a confirmation that says what it breaks, and the
// daemon takes it up at once. Only a daemon that could not (an older build) gets the note
// that offers "Restart now" (the shell restarts the daemon it owns, which is when it reads the key).
// Whether a key is asked at all (`gateway_auth`) and whether other devices
// can reach the address are shown, and are not this window's to change: the daemon has no control
// route for either, both are read when it starts. The last row stops the service itself
// (`StopService.tsx`).
import { Check, Copy, RefreshCw, RotateCw } from 'lucide-react';
import { useState } from 'react';

import { TokenField } from '../../../components/domain/TokenField';
import { Button, IconButton } from '../../../components/ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../../../components/ui/Dialog';
import { FieldMessage } from '../../../components/ui/Field';
import { Note } from '../../../components/ui/Note';
import { Switch } from '../../../components/ui/Switch';
import { useApi, useAppState } from '../../../app/AppContext';
import { useI18n } from '../../../i18n/react';
import { copyText } from '../../../lib/copyText';
import { MASK_BULLET } from '../../../lib/symbols';
import { useCopyFeedback } from '../../../lib/useCopyFeedback';
import { cn } from '../../../lib/cn';
import { describedBy, SetRow, SetSection } from '../layout';
import { publicAddress } from '../model';
import { useGateway, useRunAction } from '../useAction';
import { StopService } from './StopService';

export const CONNECTION_ID = 'connection';

/** The bullets standing for a key: its real prefix and tail are not known to the window. */
const KEY_MASK = MASK_BULLET.repeat(24);

function CopyAddress({ address, dim }: { readonly address: string; readonly dim: boolean }) {
  const { t } = useI18n();
  const { copied, copy } = useCopyFeedback();
  return (
    <>
      <code className={cn('font-mono text-code', dim ? 'text-fg-3' : 'text-fg')}>{address}</code>
      <span aria-live="polite" className={cn('text-xs font-medium text-good-fg', !copied && 'sr-only')}>
        {copied ? t('a11y.copied') : null}
      </span>
      <IconButton
        dense
        icon={copied ? Check : Copy}
        label={t('settings.connection.addressCopy')}
        done={copied}
        onClick={() => {
          void copy(() => copyText(address));
        }}
      />
    </>
  );
}

function RegenerateDialog({ open, onOpenChange, onDone }: { readonly open: boolean; readonly onOpenChange: (open: boolean) => void; readonly onDone: (takenUp: boolean) => void }) {
  const { t } = useI18n();
  const api = useApi();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const confirm = (): void => {
    setBusy(true);
    setFailure(null);
    api.token.regenerate().then(
      (takenUp) => {
        setBusy(false);
        onOpenChange(false);
        onDone(takenUp);
      },
      (error: unknown) => {
        setBusy(false);
        setFailure(error instanceof Error ? error.message : t('settings.common.saveFailed'));
      },
    );
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!busy) {
          setFailure(null);
          onOpenChange(next);
        }
      }}
    >
      <DialogContent title={t('settings.connection.regenerateTitle')} description={t('settings.connection.regenerateBody')}>
        {failure === null ? <div className="h-4" /> : (
          <DialogBody className="pt-3 pb-4">
            <FieldMessage tone="error">{failure}</FieldMessage>
          </DialogBody>
        )}
        <DialogFooter summary={t('settings.connection.regenerateSummary')}>
          <Button
            variant="ghost"
            disabled={busy}
            onClick={() => {
              onOpenChange(false);
            }}
          >
            {t('settings.common.cancel')}
          </Button>
          <Button variant="danger" busy={busy} disabled={busy} onClick={confirm}>
            {t('settings.connection.regenerateConfirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

type Restart = 'ready' | 'busy' | 'done';

/**
 * What follows a new key: the daemon checks the old one until it restarts, so the note offers the
 * restart. The job is awaited (the shell answers when the daemon is back, which takes a while); the
 * row keeps its own answer while the page head says the service is gone for a moment, and a refusal
 * (a window opened to attach only, a daemon that will not stop) is the shell's own words.
 */
function NewKey() {
  const { t } = useI18n();
  const run = useRunAction();
  const [phase, setPhase] = useState<Restart>('ready');
  const [failure, setFailure] = useState<string | null>(null);
  const restart = (): void => {
    setPhase('busy');
    setFailure(null);
    void run({ action: 'control', command: { action: 'restart_daemon' } }).then((outcome) => {
      if (outcome.ok) {
        setPhase('done');
        return;
      }
      setPhase('ready');
      setFailure(outcome.message ?? t('settings.connection.restartFailed'));
    });
  };
  return (
    <div className="mt-1 grid gap-1.5" data-restart={phase}>
      {phase === 'done' ? (
        <Note lead={t('settings.connection.restartDone')}>{t('settings.connection.restartDoneBody')}</Note>
      ) : (
        <Note lead={t('settings.connection.regenerateDone')}>
          {t('settings.connection.regenerateDoneBody')}
          <span className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1.5">
            <Button size="sm" icon={RotateCw} className="text-fg" busy={phase === 'busy'} disabled={phase === 'busy'} onClick={restart}>
              {phase === 'busy' ? t('settings.connection.restarting') : t('settings.connection.restartNow')}
            </Button>
            <span role="status">{phase === 'busy' ? t('settings.connection.restartingBody') : null}</span>
          </span>
        </Note>
      )}
      {failure === null ? null : <FieldMessage tone="error">{failure}</FieldMessage>}
    </div>
  );
}

export function Connection() {
  const { t } = useI18n();
  const api = useApi();
  const gateway = useGateway();
  const [asking, setAsking] = useState(false);
  /** After a new key: `taken` the daemon uses it now, `restart` it checks the old one until it restarts. */
  const [generated, setGenerated] = useState<'no' | 'taken' | 'restart'>('no');
  const known = gateway !== undefined && gateway !== null;
  const lan = known && gateway.lan_exposed;
  const auth = known ? gateway.auth : 'unknown';
  // Simple mode says in a sentence why the switch is fixed; Expert mode names the catalog key.
  const plain = useAppState((state) => (state.prefs?.mode ?? 'simple') === 'simple');
  return (
    <SetSection id={CONNECTION_ID} title={t('settings.connection.title')}>
      <SetRow id="connection-address" label={t('settings.connection.address')} description={t('settings.connection.addressHint')}>
        {gateway === null ? (
          <span className="text-fg-3">{t('settings.common.unknown')}</span>
        ) : gateway === undefined ? null : (
          <>
            <CopyAddress address={publicAddress(gateway)} dim={!gateway.listening} />
            {gateway.listening ? null : <span className="text-xs text-fg-3">{t('settings.connection.notListening')}</span>}
          </>
        )}
      </SetRow>
      <SetRow
        id="connection-key"
        label={t('settings.connection.key')}
        description={t('settings.connection.keyHint')}
        stack
        after={
          generated === 'restart' ? (
            <NewKey />
          ) : generated === 'taken' ? (
            <Note lead={t('settings.connection.regenerateDone')}>{t('settings.connection.regenerateTakenUp')}</Note>
          ) : undefined
        }
      >
        <TokenField
          compact
          label={t('settings.connection.keyGroup')}
          mask={KEY_MASK}
          maskedLabel={t('settings.connection.keyHidden')}
          showLabel={t('settings.connection.keyShow')}
          hideLabel={t('settings.connection.keyHide')}
          copyLabel={t('settings.connection.keyCopy')}
          copiedLabel={t('a11y.copied')}
          onReveal={async () => (await api.token.reveal()).value}
          onCopy={() => api.token.copy()}
        />
        <Button
          icon={RefreshCw}
          onClick={() => {
            setAsking(true);
          }}
        >
          {t('settings.connection.regenerate')}
        </Button>
      </SetRow>
      <SetRow
        id="connection-auth"
        label={t('settings.connection.auth')}
        description={auth === 'token' ? t('settings.connection.authToken') : auth === 'off' ? t('settings.connection.authOff') : t('settings.common.unknown')}
        reason={t(plain ? 'settings.connection.authWhyPlain' : 'settings.connection.authWhy')}
      >
        <Switch
          ariaLabel={t('settings.connection.auth')}
          aria-describedby={describedBy('connection-auth', true, false)}
          checked={auth === 'token'}
          disabled
        />
      </SetRow>
      <SetRow
        id="connection-lan"
        label={t('settings.connection.lan')}
        description={`${known ? (lan ? t('settings.connection.lanOn') : t('settings.connection.lanOff')) : t('settings.common.unknown')} ${t('settings.connection.lanHow')}`}
      >
        <Switch
          ariaLabel={t('settings.connection.lan')}
          aria-describedby={describedBy('connection-lan', true, false)}
          checked={lan}
          disabled
        />
      </SetRow>
      <StopService />
      <RegenerateDialog
        open={asking}
        onOpenChange={setAsking}
        onDone={(takenUp) => {
          setGenerated(takenUp ? 'taken' : 'restart');
        }}
      />
    </SetSection>
  );
}
