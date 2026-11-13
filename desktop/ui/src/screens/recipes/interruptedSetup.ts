// Which one-button setup was cut off by the end of the app. The product keeps its jobs in
// memory only, so after a restart a setup that was still running has left no job behind, and its row
// would offer "Set up" as if nothing had happened. The window remembers the job it started and the
// pair it was for; a job the product lists has its own state (running, ended), and one it does not
// list belonged to an app that ended before it did: that setup was interrupted, and its row offers to
// continue (the chain picks up the files that are already there). A setup that ended in any way is
// forgotten as soon as the window sees it end (the list, or the setup's own "done" view), and a record
// whose pair is set up already is one that ended unseen, never an interrupted setup. The record is a per-window convenience in the
// webview's storage: without it the row simply offers "Set up", as it did before.
import type { JobSnapshot, ModelRow, Pair, PurposeList } from '../../api';
import { driversOf } from '../wizard/setupJob';
import { isHere } from './pairRows';

const KEY = 'ib.setup.started';

/** The setup a window started: its driver job and the pair it was for. */
export interface StartedSetup {
  readonly job: string;
  readonly pair: string;
}

/** The storage the record lives in; `null` where the page has none. */
export type SetupStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> | null;

function pageStorage(): SetupStorage {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/** The record, or `null` when there is none or it is not one. */
export function readStarted(storage: SetupStorage = pageStorage()): StartedSetup | null {
  try {
    const value: unknown = JSON.parse(storage?.getItem(KEY) ?? 'null');
    if (typeof value !== 'object' || value === null) return null;
    const { job, pair } = value as Record<string, unknown>;
    return typeof job === 'string' && typeof pair === 'string' ? { job, pair } : null;
  } catch {
    return null;
  }
}

/** Remembers the setup this window has just started. */
export function rememberStarted(started: StartedSetup, storage: SetupStorage = pageStorage()): void {
  try {
    storage?.setItem(KEY, JSON.stringify(started));
  } catch {
    // A page without storage only loses the hint after a restart.
  }
}

/** What a start of the setup of `pair` does with the job it is answered: remember it, then `track` it. */
export function startedBy(pair: string, track: (job: string) => void, storage: SetupStorage = pageStorage()): (job: string) => void {
  return (job) => {
    rememberStarted({ job, pair }, storage);
    track(job);
  };
}

/** Forgets the record. */
export function forgetStarted(storage: SetupStorage = pageStorage()): void {
  try {
    storage?.removeItem(KEY);
  } catch {
    // Nothing to forget where nothing could be stored.
  }
}

/** What the record means against the product's jobs now. */
export type StartedState = { readonly kind: 'none' | 'listed' | 'ended' } | { readonly kind: 'interrupted'; readonly pair: string };

/**
 * A record whose job the product no longer lists was interrupted, unless its pair is set up already
 * (`isSetUp`): then the setup ended before the app did, and the record is only left over.
 */
export function startedStateOf(
  started: StartedSetup | null,
  jobs: readonly JobSnapshot[],
  isSetUp: (pair: string) => boolean = () => false,
): StartedState {
  if (started === null) return { kind: 'none' };
  const job = driversOf(jobs).find((candidate) => candidate.id === started.job);
  if (job === undefined) return isSetUp(started.pair) ? { kind: 'ended' } : { kind: 'interrupted', pair: started.pair };
  return job.status === 'queued' || job.status === 'running' ? { kind: 'listed' } : { kind: 'ended' };
}

/** Whether the pair `id` of the recommendation is set up: its model is one of the catalog's `rows`. */
export function setUpIn(lists: readonly PurposeList[], rows: readonly Pick<ModelRow, 'file' | 'model_ref'>[]): (id: string) => boolean {
  return (id) => {
    const pair = pairOfId(lists, id);
    return pair !== null && isHere(pair, rows);
  };
}

/** The pair `id` wherever the recommendation names it: a top, an alternative, or one engine's own list. */
export function pairOfId(lists: readonly PurposeList[], id: string): Pair | null {
  const all = lists.flatMap((list) => [
    ...(list.top === null ? [] : [list.top]),
    ...list.alternatives,
    ...(list.by_engine ?? []).flatMap((group) => [group.top, ...group.alternatives]),
  ]);
  return all.find((pair) => pair.id === id) ?? null;
}
