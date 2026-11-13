// The downloads that have no card yet. A download from the hub adds its row to the catalog only once
// the file is verified, so while it runs no card can show it, and after the sheet was closed it was
// visible nowhere. A one-button setup is the same: its model comes in long before a card exists, and
// outside the wizard it was visible nowhere either (WIN-166). Each one is a line above the cards with
// the card's own download row: the name, the amount, the bar and the cancel. A setup's line names the
// model it sets up, leads to its progress in the wizard, and its cancel asks first, as the wizard's
// does, when it would delete what has come in. A download a card already shows is not repeated here,
// and neither is the download a setup runs for its pair: the setup's own line stands for it.
import { useState } from 'react';
import { useNavigate } from 'react-router';

import type { JobSnapshot } from '../../api';
import type { SetupProgress } from '../../api/pairs';
import { WIZARD } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { CancelSetupDialog } from '../wizard/CancelSetupDialog';
import type { WizardAsk } from '../wizard/nav';
import { driversOf, partialBytes } from '../wizard/setupJob';
import { DownloadRow } from './DownloadRow';
import type { Download } from './items';
import { bytesText } from './words';

const OPEN: readonly JobSnapshot['status'][] = ['queued', 'running'];
/** The label the product service gives a download job (`action_label` of `product/service.rs`). */
const LABEL = /^Download (.+) of ([^ ]+)$/;

/** A line of the strip: the job, its progress, the name it shows, and the setup it drives, if any. */
export interface HubDownload extends Download {
  readonly file: string;
  /** The one-button setup this job drives; `null` for a download of the hub. */
  readonly setup: SetupProgress | null;
}

/** 0 to 100 from the job's fraction, else from its bytes; `null` while neither is known. */
function percentOf(job: JobSnapshot): number | null {
  const fraction = job.progress ?? (job.total_bytes !== null && job.total_bytes > 0 ? job.downloaded_bytes / job.total_bytes : null);
  return fraction === null ? null : Math.min(100, Math.max(0, Math.round(fraction * 100)));
}

/** The one-button setups that run, newest first: they are shown wherever downloads are. */
export function setupDownloadsOf(jobs: readonly JobSnapshot[]): readonly HubDownload[] {
  return driversOf(jobs)
    .filter((job) => OPEN.includes(job.status))
    .map((job) => ({ job, percent: percentOf(job), file: job.setup.label, setup: job.setup }));
}

/** The running setups, then the running downloads of the hub no card shows, oldest first. */
export function hubDownloadsOf(jobs: readonly JobSnapshot[], shown: ReadonlySet<string>): readonly HubDownload[] {
  const setups = setupDownloadsOf(jobs);
  if (setups.some((download) => download.setup?.now === 'model')) return setups;
  const hub = jobs
    .flatMap((job) => {
      const file = LABEL.exec(job.label)?.[1];
      if (file === undefined || !OPEN.includes(job.status) || job.setup !== null || shown.has(job.id)) return [];
      return [{ job, percent: percentOf(job), file, setup: null }];
    })
    .reverse();
  return [...setups, ...hub];
}

interface HubDownloadsProps {
  readonly downloads: readonly HubDownload[];
  readonly onCancel: (job: JobSnapshot) => void;
}

export function HubDownloads({ downloads, onCancel }: HubDownloadsProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const navigate = useNavigate();
  const [asking, setAsking] = useState<HubDownload | null>(null);
  if (downloads.length === 0) return null;
  const cancel = (download: HubDownload): void => {
    if (scrapped(download) === null) onCancel(download.job);
    else setAsking(download);
  };
  const askedSize = asking === null ? null : scrapped(asking);
  return (
    <section aria-label={t('models.download.hubLabel')} className="mb-4 grid gap-3">
      {downloads.map((download) => {
        const pair = download.setup?.pair ?? null;
        return (
          <div key={download.job.id} className="grid min-w-0 gap-1.5 rounded-lg border border-line bg-panel px-4 py-3">
            <div className="flex min-w-0 items-center gap-2">
              <p className="m-0 min-w-0 truncate text-md leading-5 font-medium" title={download.file}>
                {pair === null ? download.file : t('models.download.setupNamed', { model: download.file })}
              </p>
              {pair === null ? null : (
                <Button
                  size="sm"
                  variant="ghost"
                  className="ml-auto"
                  aria-label={t('recipes.suggestions.settingUpNamed', { model: download.file })}
                  onClick={() => {
                    const ask: WizardAsk = { step: 'recommend', pair };
                    void navigate(WIZARD.path, { state: ask });
                  }}
                >
                  {t('models.download.setupShow')}
                </Button>
              )}
            </div>
            <DownloadRow
              download={download}
              name={download.file}
              // A setup's cancel is said in words, as the wizard says it: the cross alone was missed.
              {...(pair === null ? {} : { cancelText: t('wizard.recommend.cancel') })}
              onCancel={() => {
                cancel(download);
              }}
            />
          </div>
        );
      })}
      {asking === null || askedSize === null ? null : (
        <CancelSetupDialog
          size={bytesText(askedSize, i18n)}
          checking={asking.job.stage === 'verifying'}
          onKeep={() => {
            setAsking(null);
          }}
          onCancel={() => {
            onCancel(asking.job);
            setAsking(null);
          }}
        />
      )}
    </section>
  );
}

/** What a cancel of a setup's line would delete, as the wizard words it; `null` for a cancel that needs no question. */
function scrapped(download: HubDownload): number | null {
  const { setup, job } = download;
  return setup === null ? null : partialBytes({ kind: 'running', job: { ...job, setup }, setup });
}
