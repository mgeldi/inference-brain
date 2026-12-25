// Which Hugging Face download was cut off by the end of the app, the way `recipes/
// interruptedSetup.ts` knows it of a one-button setup. The product keeps its jobs in memory only, so a
// download still running when the app was killed leaves no job behind, while its partial stays in
// staging and the same download started again continues it. The window remembers the download it
// started — the job and the very request it sent — and a job the product no longer lists, for a file
// that is not a model on this PC, was interrupted: Models offers to continue it (the same request
// again) or to discard what came in (`discard_download`). A download that ended in any way is
// forgotten as soon as the window sees it end. The record is a per-window convenience in the
// webview's storage: without it nothing is offered, as before.
import type { DownloadAdd, DownloadPart, JobSnapshot, ModelRow } from '../../api';
import type { SetupStorage } from '../recipes/interruptedSetup';

const KEY = 'ib.download.started';

/** The download a window started: its job, and the request that started it. */
export interface StartedDownload {
  readonly job: string;
  readonly repo: string;
  readonly file: string;
  readonly sha256: string;
  readonly add: DownloadAdd | null;
  /** The other files of a split model. */
  readonly parts?: readonly DownloadPart[];
}

function partOf(value: unknown): DownloadPart | null {
  if (typeof value !== 'object' || value === null) return null;
  const { file, expected_sha256: digest } = value as Record<string, unknown>;
  return typeof file === 'string' && typeof digest === 'string' ? { file, expected_sha256: digest } : null;
}

function pageStorage(): SetupStorage {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/** The record, or `null` when there is none or it is not one. */
export function readDownload(storage: SetupStorage = pageStorage()): StartedDownload | null {
  try {
    const value: unknown = JSON.parse(storage?.getItem(KEY) ?? 'null');
    if (typeof value !== 'object' || value === null) return null;
    const { job, repo, file, sha256, add, parts: others } = value as Record<string, unknown>;
    if (typeof job !== 'string' || typeof repo !== 'string' || typeof file !== 'string' || typeof sha256 !== 'string') return null;
    const parts = Array.isArray(others) ? others.map(partOf) : [];
    if (parts.some((part) => part === null)) return null;
    return { job, repo, file, sha256, add: typeof add === 'object' && add !== null ? (add as DownloadAdd) : null, ...(parts.length > 0 ? { parts: parts.filter((part) => part !== null) } : {}) };
  } catch {
    return null;
  }
}

/** Remembers the download this window has just started. */
export function rememberDownload(started: StartedDownload, storage: SetupStorage = pageStorage()): void {
  try {
    storage?.setItem(KEY, JSON.stringify(started));
  } catch {
    // A page without storage only loses the hint after a restart.
  }
}

/** Forgets the record. */
export function forgetDownload(storage: SetupStorage = pageStorage()): void {
  try {
    storage?.removeItem(KEY);
  } catch {
    // Nothing to forget where nothing could be stored.
  }
}

/** What the record means against the product's jobs and the models now. */
export type DownloadState =
  | { readonly kind: 'none' | 'listed' | 'ended' }
  | { readonly kind: 'interrupted'; readonly download: StartedDownload };

/** Whether `file` (a repository path) is the file of a model of `rows`. */
function isModelHere(file: string, rows: readonly Pick<ModelRow, 'file'>[]): boolean {
  const leaf = file.split('/').pop() ?? file;
  return rows.some((row) => row.file !== '' && row.file.replaceAll('\\', '/').split('/').pop() === leaf);
}

/**
 * A record whose job the product lists is that job's (running or ended); one it does not list was
 * interrupted, unless its file is a model here already: then it ended before the app did.
 */
export function downloadStateOf(
  started: StartedDownload | null,
  jobs: readonly JobSnapshot[],
  rows: readonly Pick<ModelRow, 'file'>[],
): DownloadState {
  if (started === null) return { kind: 'none' };
  const job = jobs.find((candidate) => candidate.id === started.job);
  if (job !== undefined) return job.status === 'queued' || job.status === 'running' ? { kind: 'listed' } : { kind: 'ended' };
  return isModelHere(started.file, rows) ? { kind: 'ended' } : { kind: 'interrupted', download: started };
}
