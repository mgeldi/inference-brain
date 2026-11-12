// The Hugging Face downloads that have no card yet (WIN-143). A download from the hub adds its row to
// the catalog only once the file is verified, so while it runs no card can show it, and after the
// sheet was closed it was visible nowhere. Each one is a line above the cards with the card's own
// download row: the file, the amount, the bar and the cancel. A download a card already shows, and
// the one a one-button setup runs for its pair (its row on "Suitable for this PC" shows that), are
// not repeated here.
import type { JobSnapshot } from '../../api';
import { useI18n } from '../../i18n/react';
import { driversOf } from '../wizard/setupJob';
import { DownloadRow } from './DownloadRow';
import type { Download } from './items';

const OPEN: readonly JobSnapshot['status'][] = ['queued', 'running'];
/** The label the product service gives a download job (`action_label` of `product/service.rs`). */
const LABEL = /^Download (.+) of ([^ ]+)$/;

/** A download of the hub that no card shows: the job, its progress and the file it fetches. */
export interface HubDownload extends Download {
  readonly file: string;
}

/** The running downloads of the hub no card shows, oldest first. */
export function hubDownloadsOf(jobs: readonly JobSnapshot[], shown: ReadonlySet<string>): readonly HubDownload[] {
  const setupFetches = driversOf(jobs).some((job) => OPEN.includes(job.status) && job.setup.now === 'model');
  if (setupFetches) return [];
  return jobs
    .flatMap((job) => {
      const file = LABEL.exec(job.label)?.[1];
      if (file === undefined || !OPEN.includes(job.status) || job.setup !== null || shown.has(job.id)) return [];
      const percent = job.progress === null ? null : Math.min(100, Math.max(0, Math.round(job.progress * 100)));
      return [{ job, percent, file }];
    })
    .reverse();
}

interface HubDownloadsProps {
  readonly downloads: readonly HubDownload[];
  readonly onCancel: (job: JobSnapshot) => void;
}

export function HubDownloads({ downloads, onCancel }: HubDownloadsProps) {
  const { t } = useI18n();
  if (downloads.length === 0) return null;
  return (
    <section aria-label={t('models.download.hubLabel')} className="mb-4 grid gap-3">
      {downloads.map((download) => (
        <div key={download.job.id} className="grid min-w-0 gap-1.5 rounded-lg border border-line bg-panel px-4 py-3">
          <p className="m-0 min-w-0 truncate text-md leading-5 font-medium" title={download.file}>
            {download.file}
          </p>
          <DownloadRow
            download={download}
            name={download.file}
            onCancel={() => {
              onCancel(download.job);
            }}
          />
        </div>
      ))}
    </section>
  );
}
