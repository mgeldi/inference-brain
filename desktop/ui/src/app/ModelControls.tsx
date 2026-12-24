// The two buttons at the foot of the sidebar: unload the model (the next request loads it again), and
// the pause, which unloads it and lets nothing load until it is ended. The tray's check mark is the
// same pause. Both are typed control actions of the daemon; a refusal is a toast in its own words.
import { MoonStar, Pause } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { useEffect, useState } from 'react';

import type { ControlAction, JobSnapshot } from '../api';
import { Button, IconButton } from '../components/ui/Button';
import { Tooltip } from '../components/ui/Tooltip';
import { useI18n } from '../i18n/react';
import { useApi, useAppState, useStore } from './AppContext';
import { useRail } from './useRail';

interface ControlProps {
  readonly icon: LucideIcon;
  readonly label: string;
  readonly hint: string;
  readonly disabled: boolean;
  readonly pressed?: boolean;
  readonly onClick: () => void;
}

/** One control: a small button with its word, or its icon alone in the rail. */
function Control({ icon, label, hint, disabled, pressed, onClick }: ControlProps) {
  const rail = useRail();
  const paused = pressed === true ? 'bg-warn-soft text-warn-fg hover:bg-warn-soft hover:text-warn-fg' : undefined;
  if (rail) {
    return (
      <Tooltip content={hint} side="right">
        <IconButton icon={icon} label={label} tip={false} pressed={pressed} disabled={disabled} onClick={onClick} className={paused} />
      </Tooltip>
    );
  }
  return (
    <Tooltip content={hint}>
      <Button variant="ghost" size="sm" icon={icon} aria-pressed={pressed} disabled={disabled} onClick={onClick} className={paused}>
        {label}
      </Button>
    </Tooltip>
  );
}

/** Sends a control action and tells its refusal, whether the call or the job behind it was refused. */
function useControl(): { readonly busy: boolean; readonly send: (command: ControlAction) => void } {
  const api = useApi();
  const store = useStore();
  const [sent, setSent] = useState<string | null>(null);
  const job = useAppState((state): JobSnapshot | null => state.product?.jobs.find((candidate) => candidate.id === sent) ?? null);
  const ended = job !== null && job.status !== 'queued' && job.status !== 'running';
  const refused = ended && job.status === 'failed' ? (job.error ?? '') : null;

  useEffect(() => {
    if (!ended) return;
    if (refused !== null) store.dispatch({ kind: 'toast', toast: failedToast(refused) });
    setSent(null);
  }, [ended, refused, store]);

  const send = (command: ControlAction): void => {
    api.dispatch({ action: 'control', command }).then(setSent, (error: unknown) => {
      store.dispatch({ kind: 'toast', toast: failedToast(error instanceof Error ? error.message : '') });
    });
  };
  return { busy: sent !== null && !ended, send };
}

function failedToast(words: string) {
  const title = 'modelControls.failed' as const;
  return words === ''
    ? ({ kind: 'bad', title } as const)
    : ({ kind: 'bad', title, description: 'models.refused.reason', values: { reason: words } } as const);
}

/** "Unload" and "Pause". */
export function ModelControls() {
  const { t } = useI18n();
  const { busy, send } = useControl();
  const connected = useAppState((state) => state.connection === 'connected' && state.dashboard !== null);
  const running = useAppState((state) => state.dashboard?.status.state === 'running');
  const paused = useAppState((state) => state.dashboard?.status.model_loading_paused ?? false);
  return (
    <div role="group" aria-label={t('modelControls.group')} className="flex items-center gap-1 max-[959px]:flex-col">
      <Control
        icon={MoonStar}
        label={t('modelControls.unload')}
        hint={t('modelControls.unloadHint')}
        disabled={!connected || !running || busy}
        onClick={() => {
          send({ action: 'unload' });
        }}
      />
      <Control
        icon={Pause}
        label={t('modelControls.pause')}
        hint={paused ? t('modelControls.resumeHint') : t('modelControls.pauseHint')}
        disabled={!connected || busy}
        pressed={paused}
        onClick={() => {
          send({ action: 'set_model_loading', paused: !paused });
        }}
      />
    </div>
  );
}
