// Localized stages of an engine install. Byte counters on the job belong to the download
// and may keep their last values while the engine is unpacked and tested.
import type { JobSnapshot } from '../../api';
import type { I18n } from '../../i18n';
import { percentOf } from './model';

export function installStage(job: JobSnapshot, i18n: I18n): string {
  switch (job.stage) {
    case 'unknown':
    case 'preparing':
      return i18n.t('engines.status.preparing');
    case 'building':
      return i18n.t('engines.status.building');
    default:
      return i18n.t(`engines.stage.${job.stage}`);
  }
}

export function downloadPercent(job: JobSnapshot): number | null {
  if (job.stage !== 'downloading') return null;
  if (job.total_bytes !== null && job.total_bytes > 0) {
    const fraction = Math.max(0, Math.min(1, job.downloaded_bytes / job.total_bytes));
    return Math.round(fraction * 100);
  }
  return percentOf(job);
}
