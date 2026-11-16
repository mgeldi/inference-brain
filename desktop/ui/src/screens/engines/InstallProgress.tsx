import type { JobSnapshot } from '../../api';
import { StateGlyph } from '../../components/state/StateGlyph';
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
  // A tool compiles the engine: no bytes, no rate, no time left, so no percent and no bar, only that it works.
  const building = job.stage === 'building';
  return (
    <div className="grid gap-2 border-b border-line px-4 py-3">
      <div className="flex items-center gap-2">
        {building ? <StateGlyph name="loading" size={12} color="quiet" /> : null}
        <b className="font-medium">{t(building ? 'engines.status.building' : 'engines.status.installing')}</b>
        {building ? null : <span className="text-fg-2 tabular-nums">{percent === null ? t('engines.status.preparing') : format.percent(percent / 100)}</span>}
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
      {building ? null : <Progress value={percent ?? 0} label={t('engines.status.installing')} />}
    </div>
  );
}
