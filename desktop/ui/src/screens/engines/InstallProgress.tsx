import type { JobSnapshot } from '../../api';
import { Button } from '../../components/ui/Button';
import { Progress } from '../../components/ui/Progress';
import { useI18n } from '../../i18n/react';
import { percentOf } from './model';

interface InstallProgressProps {
  readonly job: JobSnapshot;
  readonly onCancel: (job: JobSnapshot) => void;
}

/** An install that runs, in the side panel: the stage and percent as text, the bar, and the way out. */
export function InstallProgress({ job, onCancel }: InstallProgressProps) {
  const { t, format } = useI18n();
  const percent = percentOf(job);
  return (
    <div className="grid gap-2 border-b border-line px-4 py-3">
      <div className="flex items-center gap-2">
        <b className="font-medium">{t('engines.status.installing')}</b>
        <span className="text-fg-2 tabular-nums">{percent === null ? t('engines.status.preparing') : format.percent(percent / 100)}</span>
        <Button
          className="ml-auto"
          size="sm"
          variant="ghost"
          onClick={() => {
            onCancel(job);
          }}
        >
          {t('engines.action.cancel')}
        </Button>
      </div>
      <Progress value={percent ?? 0} label={t('engines.status.installing')} />
    </div>
  );
}
