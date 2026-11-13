// What a card shows in place of its tags while its weights are coming in: the amount and the
// percent in words, the bar, and the way to stop it. Progress is not a verdict, so the bar is neutral.
import { X } from 'lucide-react';

import { Button, IconButton } from '../../components/ui/Button';
import { Progress } from '../../components/ui/Progress';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import type { Download } from './items';
import { bytesText } from './words';

interface DownloadRowProps {
  readonly download: Download;
  readonly name: string;
  readonly onCancel: () => void;
  /** A cancel said in words (a setup's "Cancel setup") in place of the bare cross. */
  readonly cancelText?: string;
}

export function DownloadRow({ download, name, onCancel, cancelText }: DownloadRowProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const { job, percent } = download;
  const total = job.total_bytes;
  const amount =
    total === null
      ? bytesText(job.downloaded_bytes, i18n)
      : t('models.download.amount', { done: bytesText(job.downloaded_bytes, i18n), total: bytesText(total, i18n) });
  return (
    <>
      <div className="flex min-w-0 items-center gap-2 text-xs text-fg-2 tabular-nums">
        <span className="min-w-0 truncate">
          {percent === null ? null : <b className="font-medium text-fg">{format.percent(percent / 100)}</b>}
          {percent === null ? null : SPACE + MIDDLE_DOT + SPACE}
          {amount}
        </span>
        {cancelText === undefined ? (
          <IconButton
            dense
            small
            icon={X}
            label={t('models.action.named', { action: t('models.action.cancelDownload'), model: name })}
            onClick={onCancel}
            className="relative z-1 ml-auto"
          />
        ) : (
          <Button
            size="sm"
            variant="ghost"
            className="relative z-1 ml-auto"
            aria-label={t('models.action.named', { action: cancelText, model: name })}
            onClick={onCancel}
          >
            {cancelText}
          </Button>
        )}
      </div>
      <Progress value={percent ?? 0} label={t('models.download.label')} />
    </>
  );
}
