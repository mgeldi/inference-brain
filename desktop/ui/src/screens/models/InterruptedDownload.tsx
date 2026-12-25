// A Hugging Face download the end of the app cut off: a line above the cards, beside the
// downloads that run, that says so and offers to continue it (the same request again: the product
// continues the partial it kept) or to discard the part that came in. Both forget the record; a
// continue remembers the new job instead. `downloadRecord.ts` says when a download counts as
// interrupted.
import { useEffect, useState } from 'react';

import type { JobSnapshot, ModelRow } from '../../api';
import { useApi } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { downloadStateOf, forgetDownload, readDownload, rememberDownload } from './downloadRecord';

interface InterruptedDownloadProps {
  readonly jobs: readonly JobSnapshot[] | null;
  readonly rows: readonly ModelRow[];
}

export function InterruptedDownload({ jobs, rows }: InterruptedDownloadProps) {
  const { t } = useI18n();
  const api = useApi();
  const [started, setStarted] = useState(() => readDownload());
  const [busy, setBusy] = useState(false);
  const state = jobs === null ? { kind: 'listed' as const } : downloadStateOf(started, jobs, rows);
  useEffect(() => {
    if (state.kind !== 'ended') return;
    forgetDownload();
    setStarted(null);
  }, [state.kind]);
  if (state.kind !== 'interrupted') return null;
  const { download } = state;
  const parts = download.parts ?? [];
  const settle = (): void => {
    forgetDownload();
    setStarted(null);
    setBusy(false);
  };
  const resume = (): void => {
    setBusy(true);
    void api
      .dispatch({ action: 'download_model', repo: download.repo, file: download.file, expected_sha256: download.sha256, ...(download.add === null ? {} : { add: download.add }), ...(parts.length === 0 ? {} : { parts }) })
      .then((job) => {
        rememberDownload({ ...download, job });
        setStarted({ ...download, job });
        setBusy(false);
      })
      .catch(() => {
        setBusy(false);
      });
  };
  const discard = (): void => {
    setBusy(true);
    // the part it stopped in is not known here: a discard of one with no partial is nothing to do
    const files = [{ file: download.file, expected_sha256: download.sha256 }, ...parts];
    void Promise.all(files.map((part) => api.dispatch({ action: 'discard_download', repo: download.repo, ...part })))
      .then(settle)
      .catch(() => {
        setBusy(false);
      });
  };
  return (
    <section aria-label={t('models.download.interruptedTitle')} className="mb-4 grid min-w-0 gap-1.5 rounded-lg border border-line bg-panel px-4 py-3">
      <p className="m-0 min-w-0 truncate text-md leading-5 font-medium" title={download.file}>
        {t('models.download.interruptedNamed', { file: download.file })}
      </p>
      <p className="m-0 text-xs leading-[18px] text-fg-2">{t('models.download.interruptedBody')}</p>
      <div className="flex flex-wrap justify-end gap-2">
        <Button size="sm" variant="ghost" disabled={busy} aria-label={t('models.download.discardNamed', { file: download.file })} onClick={discard}>
          {t('models.download.discard')}
        </Button>
        <Button size="sm" variant="secondary" disabled={busy} aria-label={t('models.download.resumeNamed', { file: download.file })} onClick={resume}>
          {t('models.download.resume')}
        </Button>
      </div>
    </section>
  );
}
