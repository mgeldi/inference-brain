// What the Engines screen does to the product service, one function per thing a person can ask for,
// each through the action that exists for it. A job that outlives the click (an install) is followed
// until it ends and its end becomes a toast, so that it is told wherever the person looks. Nothing
// here changes a catalog or a file itself: the answer to every action is the next product snapshot.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type { InstallPlan, JobId, JobSnapshot, ProductAction, RuntimeRegistration } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { refusalKey } from '../../app/refusalWords';
import type { MessageKey, MessageValues } from '../../i18n';
import { useSingleFlight } from '../../lib/singleFlight';
import { faultOf, type Fault } from './faults';
import { isSettled, useRunner, type Outcome } from './jobs';
import type { Build } from './model';
import { moveAction, moveReport } from './moveModels';
import { overallOf, partSizes } from './parts';
import { cancelledBody, planOf } from './plan';

export type PlanResult =
  | { readonly ok: true; readonly plan: InstallPlan }
  | { readonly ok: false; readonly words: string; readonly fault: Fault | null };

export interface Control {
  /** The install job that belongs to a row, while it runs: by the row's key. */
  readonly jobOf: (rowKey: string) => JobSnapshot | null;
  readonly findPlan: (backend: string, variant?: string) => Promise<PlanResult>;
  /**
   * Installs `plan` for the row and follows the job; the toast says how it ended. Resolves with
   * `false` and does nothing when an install of the same row is already under way: a second press
   * is not a second install. `runtime` is the registration the install updates (the row's own, for
   * a build), or `null` for an engine that is not there.
   */
  readonly install: (plan: InstallPlan, rowKey: string, engine: string, runtime: string | null) => Promise<boolean>;
  readonly adopt: (registration: RuntimeRegistration) => Promise<Outcome>;
  readonly rollback: (build: Build, engine: string) => Promise<void>;
  /** Puts the revision the registration kept of runtime `id` back (the roll back), and tells the version it is back to. */
  readonly restore: (id: string, engine: string, version: string) => Promise<void>;
  readonly remove: (build: Build, deleteFiles: boolean, engine: string) => Promise<Outcome>;
  /** EN5: moves the models of `from` onto `to` (named `target` in the toast, which says so when the move went through). */
  readonly moveModels: (from: Build, to: Build, target: string) => Promise<Outcome>;
  readonly cancel: (jobId: JobId) => void;
}

export function useControl(): Control {
  const api = useApi();
  const store = useStore();
  const runner = useRunner();
  const jobs = useAppState((state) => state.product?.jobs);
  const [tracked, setTracked] = useState<ReadonlyMap<string, JobId>>(new Map());
  /** The sizes of the archives of an install that has several, by row: the job reports each on its own, the row shows the whole. */
  const archives = useRef(new Map<string, readonly number[]>());
  const alive = useRef(true);
  const flight = useSingleFlight();
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  // The values are typed by the two messages: a placeholder the call does not fill does not compile.
  const toast = useCallback(
    <T extends MessageKey, D extends MessageKey = never>(kind: 'good' | 'warn' | 'bad', title: T, values: MessageValues<T | D>, description?: D) => {
      store.dispatch({ kind: 'toast', toast: { kind, title, values, ...(description === undefined ? {} : { description }) } });
    },
    [store],
  );

  // A failed install: the cause in words when the product named one, else what the daemon said; either
  // way the toast offers the logs, where the installer's own output is kept.
  const installFailed = useCallback(
    (engine: string, outcome: Outcome) => {
      const fault = faultOf(outcome.job);
      store.dispatch({
        kind: 'toast',
        toast:
          fault === null
            ? { kind: 'bad', title: 'engines.toast.installFailed', values: { engine, words: outcome.words }, description: 'engines.toast.words', action: 'openLogs' }
            : {
                kind: 'bad',
                title: 'engines.toast.installFailed',
                values: { engine, ...fault.values },
                description: fault.key,
                action: 'openLogs',
                // A running model, or a service that did not say whether one runs, refused the install and nothing changed: the toast passes.
                ...(fault.code === 'runtime_running' || fault.code === 'runtime_state_unknown' ? { passes: true } : {}),
              },
      });
    },
    [store],
  );

  const jobOf = useCallback(
    (rowKey: string): JobSnapshot | null => {
      const id = tracked.get(rowKey);
      const job = id === undefined ? undefined : jobs?.find((candidate) => candidate.id === id);
      if (job === undefined || isSettled(job)) return null;
      const sizes = archives.current.get(rowKey);
      return sizes === undefined ? job : overallOf(job, sizes);
    },
    [tracked, jobs],
  );

  const findPlan = useCallback(
    async (backend: string, variant?: string): Promise<PlanResult> => {
      const outcome = await runner.run({ action: 'find_install_plan', backend, variant: variant ?? null });
      const plan = outcome.ok && outcome.job !== null ? planOf(outcome.job) : null;
      return plan === null ? { ok: false, words: outcome.words, fault: faultOf(outcome.job) } : { ok: true, plan };
    },
    [runner],
  );

  const install = useCallback(
    (plan: InstallPlan, rowKey: string, engine: string, runtime: string | null): Promise<boolean> =>
      flight.run(rowKey, async () => {
        const action: ProductAction = { action: 'install_runtime', plan, runtime };
        archives.current.set(rowKey, partSizes(plan));
        const started = await runner.start(action);
        if (typeof started !== 'string') {
          archives.current.delete(rowKey);
          // Refused before a job exists. The shell's own sentence names sockets and paths and is in the log; the window says it plainly.
          // It changed nothing, so the toast leaves after the normal hold.
          const plain = refusalKey(started.shell);
          store.dispatch({
            kind: 'toast',
            toast:
              plain === null
                ? { kind: 'bad', title: 'engines.toast.installFailed', values: { engine, words: started.words }, description: 'engines.toast.words', passes: true }
                : { kind: 'bad', title: 'engines.toast.installFailed', values: { engine }, description: plain, passes: true },
          });
          return;
        }
        setTracked((before) => new Map(before).set(rowKey, started));
        const outcome = await runner.settled(started);
        archives.current.delete(rowKey);
        if (alive.current) {
          setTracked((before) => {
            const next = new Map(before);
            next.delete(rowKey);
            return next;
          });
        }
        if (outcome.ok) {
          for (const entry of store.getState().toasts) {
            if (entry.title === 'engines.toast.installFailed' && entry.values?.engine === engine) {
              store.dispatch({ kind: 'dismiss', id: entry.id });
            }
          }
          toast('good', 'engines.toast.installed', { engine, version: plan.version }, 'engines.toast.installedBody');
        } else if (outcome.job?.status === 'cancelled') {
          toast('warn', 'engines.toast.installCancelled', { engine }, cancelledBody(plan));
        } else {
          installFailed(engine, outcome);
        }
      }),
    [flight, runner, store, toast, installFailed],
  );

  const adopt = useCallback(
    async (registration: RuntimeRegistration): Promise<Outcome> => {
      const outcome = await runner.run({ action: 'adopt_runtime', registration });
      if (outcome.ok) {
        toast('good', 'engines.toast.adopted', { engine: registration.label, version: registration.version }, 'engines.toast.adoptedBody');
      }
      return outcome;
    },
    [runner, toast],
  );

  const refused = useCallback(
    (outcome: Outcome): void => {
      const plain = refusalKey(outcome.shell);
      // Refused before a job existed: nothing changed, so the toast passes. A job that
      // failed keeps its toast.
      const passes = outcome.job === null ? { passes: true } : {};
      store.dispatch({
        kind: 'toast',
        toast:
          plain === null
            ? { kind: 'bad', title: 'engines.toast.failed', values: { words: outcome.words }, description: 'engines.toast.words', ...passes }
            : { kind: 'bad', title: 'engines.toast.failed', values: {}, description: plain, ...passes },
      });
    },
    [store],
  );

  const restore = useCallback(
    async (id: string, engine: string, version: string): Promise<void> => {
      const outcome = await runner.run({ action: 'rollback_runtime', id });
      if (outcome.ok) toast('good', 'engines.toast.rolledBack', { engine, version });
      else refused(outcome);
    },
    [runner, toast, refused],
  );

  const rollback = useCallback((build: Build, engine: string): Promise<void> => restore(build.runtime.id, engine, build.previous ?? ''), [restore]);

  const remove = useCallback(
    async (build: Build, deleteFiles: boolean, engine: string): Promise<Outcome> => {
      const outcome = await runner.run({ action: 'remove_runtime', id: build.runtime.id, delete_files: deleteFiles });
      if (outcome.ok) {
        if (build.runtime.ownership === 'configured') {
          // F13: an engine of the configuration loses its entry; its files were never the app's.
          toast('good', 'engines.toast.removedConfigured', { engine }, 'engines.toast.removedConfiguredBody');
        } else {
          toast('good', 'engines.toast.removed', { engine, version: build.runtime.version });
        }
      }
      return outcome;
    },
    [runner, toast],
  );

  const moveModels = useCallback(
    async (from: Build, to: Build, target: string): Promise<Outcome> => {
      const outcome = await runner.run(moveAction(from, to));
      if (moveReport(outcome).kind === 'moved') toast('good', 'engines.toast.moved', { target }, 'engines.toast.movedBody');
      return outcome;
    },
    [runner, toast],
  );

  const cancel = useCallback(
    (jobId: JobId): void => {
      void api.cancelJob(jobId).catch(() => undefined);
    },
    [api],
  );

  return useMemo(
    () => ({ jobOf, findPlan, install, adopt, rollback, restore, remove, moveModels, cancel }),
    [jobOf, findPlan, install, adopt, rollback, restore, remove, moveModels, cancel],
  );
}
