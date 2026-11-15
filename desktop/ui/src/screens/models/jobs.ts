// Running an action of the product service from the Models screen and following its job: a call
// returns a job id, the job's end arrives with the next `product` event, and a refusal can come
// either way (the call is rejected, or the job fails with its words). The page keeps no state of
// its own about a job: it reads the store, so the same end is seen whatever is on screen.
import { useCallback, useEffect, useRef } from 'react';

import type { JobId, JobSnapshot, ProductAction } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';

const SETTLED: readonly JobSnapshot['status'][] = ['succeeded', 'failed', 'cancelled'];

/** The words of a failed job: its error, else its message; empty when it said nothing. */
export function wordsOfJob(job: JobSnapshot): string {
  return (job.error ?? job.message).trim();
}

/** The words of a rejected call; empty when the rejection carries none. */
export function wordsOfRejection(rejection: unknown): string {
  return rejection instanceof Error ? rejection.message.trim() : '';
}

export interface Outcome {
  readonly ok: boolean;
  /** What a refusal said, when it said anything. */
  readonly words: string;
  /**
   * The ended job's `result`, or `null`: what the action did, in the shape of its own schema
   * (`api/archive.ts` and the rest). A rejection has none, and a caller that reads it must tolerate a
   * document that is not its shape — a job of an older shell says less than this build reads.
   */
  readonly result: unknown;
  /** How the ended job stood, for the caller that tells a cancel from a failure and a failed download from another failure; a rejection has neither. */
  readonly status?: JobSnapshot['status'];
  readonly stage?: JobSnapshot['stage'];
}

/**
 * `run(action)` sends the action and resolves with how it ended: the job's end, or the rejection.
 * It never rejects, so a caller has one path for "it did not work". `started` is told the job's id
 * once the action is sent, for a caller that follows the job's progress while it runs.
 */
export function useRunAction(): (action: ProductAction, started?: (job: JobId) => void) => Promise<Outcome> {
  const api = useApi();
  const store = useStore();
  const watching = useRef(new Map<JobId, (job: JobSnapshot) => void>());
  const jobs = useAppState((state) => state.product?.jobs);

  useEffect(() => {
    if (jobs === undefined) return;
    for (const job of jobs) {
      const done = watching.current.get(job.id);
      if (done === undefined || !SETTLED.includes(job.status)) continue;
      watching.current.delete(job.id);
      done(job);
    }
  }, [jobs]);

  return useCallback(
    async (action, started) => {
      let id: JobId;
      try {
        id = await api.dispatch(action);
      } catch (rejection) {
        return { ok: false, words: wordsOfRejection(rejection), result: null };
      }
      started?.(id);
      const outcomeOf = (job: JobSnapshot): Outcome => ({ ok: job.status === 'succeeded', words: wordsOfJob(job), result: job.result, status: job.status, stage: job.stage });
      // The job may already be over: the event that says so comes before the call returns.
      const known = store.getState().product?.jobs.find((job) => job.id === id);
      if (known !== undefined && SETTLED.includes(known.status)) return outcomeOf(known);
      return new Promise<Outcome>((resolve) => {
        watching.current.set(id, (job) => {
          resolve(outcomeOf(job));
        });
      });
    },
    [api, store],
  );
}
