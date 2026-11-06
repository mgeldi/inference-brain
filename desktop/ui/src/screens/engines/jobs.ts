// Running an action of the product service from the Engines screen and following its job: a call
// returns a job id, the job's end arrives with the next `product` event, and a refusal can come
// either way (the call is rejected, or the job fails with its words). The page keeps no state of
// its own about a job: it reads the store, so the same end is seen whatever is on screen. Unlike a
// plain "did it work", the outcome carries the finished job, because a looked-up plan is its result.
import { useCallback, useEffect, useMemo, useRef } from 'react';

import { IbError, type JobId, type JobSnapshot, type ProductAction } from '../../api';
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

/** What the shell called a rejected call, when it said (`catalog`: a change it does not make to the catalog); else `null`. */
export function shellOfRejection(rejection: unknown): string | null {
  return rejection instanceof IbError ? rejection.shell : null;
}

export interface Outcome {
  readonly ok: boolean;
  /** What a refusal said, when it said anything. */
  readonly words: string;
  /** What the shell called the refusal, when the call itself was rejected and the shell said; the page branches on it, not on `words`. */
  readonly shell?: string | null;
  /** The finished job; `null` when the call itself was rejected. */
  readonly job: JobSnapshot | null;
}

export function isSettled(job: JobSnapshot): boolean {
  return SETTLED.includes(job.status);
}

export interface Runner {
  /** Sends the action and resolves with how it ended. It never rejects. */
  readonly run: (action: ProductAction) => Promise<Outcome>;
  /** Sends the action and resolves with its job id as soon as the call is answered. */
  readonly start: (action: ProductAction) => Promise<JobId | Outcome>;
  /** Resolves when the job with `id` has ended. */
  readonly settled: (id: JobId) => Promise<Outcome>;
}

function outcomeOf(job: JobSnapshot): Outcome {
  return { ok: job.status === 'succeeded', words: wordsOfJob(job), job };
}

export function useRunner(): Runner {
  const api = useApi();
  const store = useStore();
  const watching = useRef(new Map<JobId, (job: JobSnapshot) => void>());
  const jobs = useAppState((state) => state.product?.jobs);

  useEffect(() => {
    if (jobs === undefined) return;
    for (const job of jobs) {
      const done = watching.current.get(job.id);
      if (done === undefined || !isSettled(job)) continue;
      watching.current.delete(job.id);
      done(job);
    }
  }, [jobs]);

  const settled = useCallback(
    (id: JobId): Promise<Outcome> => {
      // The job may already be over: the event that says so comes before the call returns.
      const known = store.getState().product?.jobs.find((job) => job.id === id);
      if (known !== undefined && isSettled(known)) return Promise.resolve(outcomeOf(known));
      return new Promise<Outcome>((resolve) => {
        watching.current.set(id, (job) => {
          resolve(outcomeOf(job));
        });
      });
    },
    [store],
  );

  const start = useCallback(
    async (action: ProductAction): Promise<JobId | Outcome> => {
      try {
        return await api.dispatch(action);
      } catch (rejection) {
        return { ok: false, words: wordsOfRejection(rejection), shell: shellOfRejection(rejection), job: null };
      }
    },
    [api],
  );

  const run = useCallback(
    async (action: ProductAction): Promise<Outcome> => {
      const started = await start(action);
      return typeof started === 'string' ? settled(started) : started;
    },
    [start, settled],
  );

  return useMemo(() => ({ run, start, settled }), [run, start, settled]);
}
