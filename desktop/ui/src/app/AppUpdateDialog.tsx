// "Version X is available": what an update does, its download, and what went wrong. One button does
// it all: load the file, check it, close the app, install, start again.
import type { AppUpdate, JobSnapshot } from '../api';
import { releasePage } from '../api/appUpdate';
import { Button } from '../components/ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../components/ui/Dialog';
import { FieldMessage } from '../components/ui/Field';
import { Note } from '../components/ui/Note';
import { Progress } from '../components/ui/Progress';
import { useI18n } from '../i18n/react';

interface AppUpdateDialogProps {
  readonly update: AppUpdate & { readonly newer: string };
  /** The download, while it runs. */
  readonly job: JobSnapshot | null;
  readonly busy: boolean;
  /** Why the last try failed, in the words of the shell; empty when it gave none. */
  readonly failure: string | null;
  readonly onStart: () => void;
  readonly onCancel: () => void;
  readonly onClose: () => void;
}

function Download({ job }: { readonly job: JobSnapshot }) {
  const { t, format } = useI18n();
  const total = job.total_bytes;
  return (
    <div className="grid gap-1.5">
      <Progress value={total === null || total <= 0 ? 0 : (job.downloaded_bytes / total) * 100} label={t('appUpdate.downloading')} />
      <span className="text-xs text-fg-2 tabular-nums">
        {total === null || total <= 0
          ? t('appUpdate.downloading')
          : t('appUpdate.amount', { done: format.bytes(job.downloaded_bytes), total: format.bytes(total) })}
      </span>
    </div>
  );
}

export function AppUpdateDialog({ update, job, busy, failure, onStart, onCancel, onClose }: AppUpdateDialogProps) {
  const { t } = useI18n();
  const manual = update.way === 'manual';
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent title={t('appUpdate.title', { version: update.newer })} description={t('appUpdate.installed', { version: update.current })}>
        <DialogBody>
          <p className="m-0 text-fg-2">{manual ? t('appUpdate.manual') : t('appUpdate.what')}</p>
          <a href={releasePage(update.newer)} rel="noopener noreferrer" className="justify-self-start underline">
            {manual ? t('appUpdate.releasePage') : t('appUpdate.news')}
          </a>
          {manual ? null : <Note>{t('appUpdate.stops')}</Note>}
          {job === null ? null : <Download job={job} />}
          {failure === null ? null : (
            <FieldMessage tone="error">{failure === '' ? t('appUpdate.failed') : t('appUpdate.failedWhy', { reason: failure })}</FieldMessage>
          )}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" onClick={job === null ? onClose : onCancel}>
            {job === null ? t('appUpdate.later') : t('appUpdate.cancel')}
          </Button>
          {manual ? null : (
            <Button variant="primary" busy={busy} disabled={busy} onClick={onStart}>
              {update.ready ? t('appUpdate.install') : t('appUpdate.start')}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
