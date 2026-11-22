import type { JobSnapshot } from '../../api';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { Progress } from '../../components/ui/Progress';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import { paceWords } from '../wizard/setupJob';
import { useTransfer } from '../wizard/useTransfer';
import { downloadPercent, installStage } from './installStage';

interface InstallProgressProps {
  readonly job: JobSnapshot;
  /** In the table the Cancel button already lives in the actions column. */
  readonly onCancel?: (job: JobSnapshot) => void;
}

/** Mounted only during a download, so samples before an unpacking pause do not affect the next archive's rate. */
function DownloadDetails({ job, label, percent }: { readonly job: JobSnapshot; readonly label: string; readonly percent: number | null }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const total = job.total_bytes;
  const done = format.bytes(job.downloaded_bytes);
  const size = total !== null && total > 0 ? t('engines.status.progressSize', { done, total: format.bytes(total) }) : done;
  const transfer = useTransfer(job.id, job.downloaded_bytes, total);
  return (
    <>
      {percent === null ? null : <Progress value={percent} label={label} />}
      <span className="text-xs text-fg-2 tabular-nums">{size}</span>
      {transfer === null ? null : <span className="text-xs text-fg-2 tabular-nums">{paceWords(i18n, transfer)}</span>}
    </>
  );
}

/** The current operation, shared by the engine row, details and setup wizard. */
export function InstallProgress({ job, onCancel }: InstallProgressProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const label = installStage(job, i18n);
  const percent = downloadPercent(job);
  return (
    <div className={cn('grid', onCancel === undefined ? 'max-w-[200px] gap-0.5 text-xs' : 'gap-2 border-b border-line px-4 py-3')}>
      <div className="flex items-center gap-2">
        {percent === null ? <StateGlyph name="loading" size={12} color="quiet" /> : null}
        <b className="font-medium" role={onCancel === undefined ? undefined : 'status'}>{label}</b>
        {percent === null ? null : <span className="text-fg-2 tabular-nums">{format.percent(percent / 100)}</span>}
        {onCancel === undefined ? null : (
          <Button className="ml-auto" size="sm" variant="ghost" onClick={() => { onCancel(job); }}>
            {t('engines.action.cancel')}
          </Button>
        )}
      </div>
      {job.stage === 'downloading' ? <DownloadDetails key={job.id} job={job} label={label} percent={percent} /> : null}
    </div>
  );
}
