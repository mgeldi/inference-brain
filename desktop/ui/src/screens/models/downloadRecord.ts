// Which Hugging Face download was cut off by the end of the app, the way `recipes/
// interruptedSetup.ts` knows it of a one-button setup. The product keeps its jobs in memory only, so a
// download still running when the app was killed leaves no job behind, while its partial stays in
// staging and the same download started again continues it. The window remembers the download it
// started — the job and the very request it sent — and a job the product no longer lists, for a file
// that is not a model on this PC, was interrupted: Models offers to continue it (the same request
// again) or to discard what came in (`discard_download`). A download that ended in any way is
// forgotten as soon as the window sees it end. The record is a per-window convenience in the
// webview's storage: without it nothing is offered, as before.
import type { DownloadAdd, JobSnapshot, ModelRow } from '../../api';
import type { SetupStorage } from '../recipes/interruptedSetup';

const KEY = 'ib.download.started';

/** One part of a split model still to download after the one that runs: the request for it. */
export interface QueuedPart {
  readonly file: string;
  readonly sha256: string;
  readonly add: DownloadAdd | null;
}

/**
 * The download a window started: its job, and the request that started it; for a split model, the
 * parts still to come (the part that adds the row last). The queue is part of the record so that
 * the next part starts whichever screen is open when one ends (`useDownloadContinuation`), not only
 * while the panel that started it is on screen.
 */
export interface StartedDownload {
  readonly job: string;
  readonly repo: string;
  readonly file: string;
  readonly sha256: string;
  readonly add: DownloadAdd | null;
  readonly queue?: readonly QueuedPart[];
}

/** The job word of a record whose next part is being started: no job of the product has it. */
const CLAIMED = 'claimed:';

function partOf(value: unknown): QueuedPart | null {
  if (typeof value !== 'object' || value === null) return null;
  const { file, sha256, add } = value as Record<string, unknown>;
  if (typeof file !== 'string' || typeof sha256 !== 'string') return null;
  return { file, sha256, add: typeof add === 'object' && add !== null ? (add as DownloadAdd) : null };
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
    const { job, repo, file, sha256, add, queue } = value as Record<string, unknown>;
    if (typeof job !== 'string' || typeof repo !== 'string' || typeof file !== 'string' || typeof sha256 !== 'string') return null;
    const parts = Array.isArray(queue) ? queue.map(partOf) : [];
    if (parts.some((part) => part === null)) return null;
    return { job, repo, file, sha256, add: typeof add === 'object' && add !== null ? (add as DownloadAdd) : null, ...(parts.length > 0 ? { queue: parts.filter((part) => part !== null) } : {}) };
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

/**
 * Takes the next part of the split model whose part `ended` has just ended, once: the record moves
 * on to the claimed part before anything is asked, so a second caller in the same window (the panel
 * that started the download, and the window's continuation) finds it taken and starts nothing.
 * `null` when the record is not that download's or has no part left.
 */
export interface ClaimedPart {
  /** The record as the next part's request makes it (its job is set once the product names it). */
  readonly download: StartedDownload;
  readonly next: QueuedPart;
  /** The record before the claim: what a refused request puts back. */
  readonly previous: StartedDownload;
}

export function claimNextPart(ended: string, storage: SetupStorage = pageStorage()): ClaimedPart | null {
  const record = readDownload(storage);
  const [next, ...rest] = record?.queue ?? [];
  if (record?.job !== ended || next === undefined) return null;
  const download = { ...record, file: next.file, sha256: next.sha256, add: next.add, queue: rest };
  rememberDownload({ ...download, job: `${CLAIMED}${ended}` }, storage);
  return { download, next, previous: record };
}

/** A claim whose request the product refused: the record goes back to the part that ended, to be tried again. */
export function releaseClaim(claimed: ClaimedPart, storage: SetupStorage = pageStorage()): void {
  rememberDownload(claimed.previous, storage);
}

/** What the record means against the product's jobs and the models now. */
export type DownloadState =
  | { readonly kind: 'none' | 'listed' | 'ended' }
  | { readonly kind: 'interrupted'; readonly download: StartedDownload }
  /** A part of a split model ended well and parts are still to come: the next one is started. */
  | { readonly kind: 'next'; readonly download: StartedDownload };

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
  // A next part being asked for: in flight, no job of its own yet.
  if (started.job.startsWith(CLAIMED)) return { kind: 'listed' };
  const job = jobs.find((candidate) => candidate.id === started.job);
  if (job?.status === 'succeeded' && (started.queue?.length ?? 0) > 0) return { kind: 'next', download: started };
  if (job !== undefined) return job.status === 'queued' || job.status === 'running' ? { kind: 'listed' } : { kind: 'ended' };
  return isModelHere(started.file, rows) ? { kind: 'ended' } : { kind: 'interrupted', download: started };
}
