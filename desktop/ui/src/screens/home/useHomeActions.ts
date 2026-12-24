// What the buttons of the start page do: start or wake a model, stop it, start it again, take the GPU
// back, start the daemon again. Every one is a call on the `IbApi` that either answers at once or
// starts a job whose end the store reports. A refusal reaches the person in the daemon's own words
// (a 409 or a 503 of a lease, a busy switch, a start that cannot run); it is never swallowed.
import { useCallback, useEffect, useRef, useState } from 'react';

import { IbError, type ControlAction, type JobSnapshot, type ProductAction } from '../../api';
import { useApi, useAppState } from '../../app/AppContext';
import { type I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { useStartModel } from '../preflight/PreflightProvider';
import { codeOf, DEFAULT_PRESET, portOf, type StartRequest } from '../preflight/startFlow';

export { DEFAULT_PRESET };

export type ActionName = 'start' | 'switch' | 'stop' | 'restart' | 'fallback' | 'takeBack' | 'daemon';

export interface HomeActions {
  /** The action whose call has not answered yet. */
  readonly pending: ActionName | null;
  /** Why the last action did not go through, in words; `null` when it did or none ran. */
  readonly failure: string | null;
  readonly clearFailure: () => void;
  /** Says something went wrong without an action behind it (a copy that the system refused). */
  readonly fail: (words: string) => void;
  readonly startModel: (model: string) => void;
  /** The start of a model chosen in the list "Switch model" opens; `opener` is the button, where focus returns after the memory check. */
  readonly pickModel: (model: string, opener: HTMLElement | null) => void;
  readonly stopModel: () => void;
  readonly restartModel: () => void;
  /** The daemon's own switch to the fallback model (`control: fallback`). */
  readonly fallbackModel: () => void;
  readonly takeGpuBack: () => void;
  readonly startDaemon: () => void;
}

const control = (command: ControlAction): ProductAction => ({ action: 'control', command });

/** The job `id` as the product snapshot holds it, or `null`. */
export function useJob(id: string | null): JobSnapshot | null {
  return useAppState((state) => (id === null ? null : (state.product?.jobs.find((job) => job.id === id) ?? null)));
}

/**
 * The window's own words for a refusal it has a code for: another program holds the port the start
 * was to listen on (`port_in_use`), named with the port and the way out. `null` for any other.
 */
export function codedWords(code: string | null | undefined, port: number | null | undefined, t: I18n['t']): string | null {
  if (code === 'port_in_use' && port !== null && port !== undefined) return t('home.action.portInUse', { port });
  if (code === 'model_loading_paused') return t('models.refused.paused');
  return null;
}

/** The words of a failure: the shell's own for a refusal, else the fallback; never a payload. */
export function failureWords(error: unknown, fallback: string): string {
  return error instanceof IbError && error.message !== '' ? error.message : fallback;
}

/** The actions of the start page and the state they leave behind. */
export function useHomeActions(): HomeActions {
  const api = useApi();
  const { t } = useI18n();
  const startModel = useStartModel();
  const running = useAppState((state) => (state.dashboard?.status.state === 'running' ? state.dashboard.status.model : null));
  const preset = useAppState((state) => state.dashboard?.status.preset ?? DEFAULT_PRESET);
  const [pending, setPending] = useState<ActionName | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [watched, setWatched] = useState<string | null>(null);
  /** A start that has not ended: a second one (a double click on the list) is not sent while it runs. */
  const starting = useRef(false);
  const job = useJob(watched);

  // A job the shell accepted can still fail later (the daemon refuses the start, the model does not
  // come up): the failed job's own error is what the person reads.
  useEffect(() => {
    if (job === null || job.status === 'queued' || job.status === 'running') return;
    if (job.status === 'failed') setFailure(codedWords(codeOf(job.result), portOf(job.result), t) ?? job.error ?? t('home.action.refused'));
    setWatched(null);
  }, [job, t]);

  const run = useCallback(
    (name: ActionName, work: () => Promise<string | undefined>): void => {
      setPending(name);
      setFailure(null);
      work()
        .then((jobId) => {
          if (jobId !== undefined) setWatched(jobId);
        })
        .catch((error: unknown) => {
          setFailure(failureWords(error, t('home.action.refused')));
        })
        .finally(() => {
          setPending(null);
        });
    },
    [t],
  );

  // A start is followed to its end here: a refusal with the memory check's figures is the modal's to
  // decide (`blocked`), any other refusal is words under the head.
  const startFollowed = useCallback(
    (name: ActionName, request: StartRequest): void => {
      if (starting.current) return;
      starting.current = true;
      setPending(name);
      setFailure(null);
      void startModel(request).then((result) => {
        starting.current = false;
        setPending(null);
        if (result.kind === 'refused') setFailure(codedWords(result.code, result.port, t) ?? (result.words === '' ? t('home.action.refused') : result.words));
      });
    },
    [startModel, t],
  );

  return {
    pending,
    failure,
    clearFailure: () => {
      setFailure(null);
    },
    fail: setFailure,
    startModel: (model) => {
      startFollowed('start', { kind: 'start', model, preset: DEFAULT_PRESET, port: null });
    },
    pickModel: (model, opener) => {
      startFollowed('switch', { kind: 'start', model, preset: DEFAULT_PRESET, port: null, opener });
    },
    stopModel: () => {
      run('stop', () => api.dispatch(control({ action: 'unload' })));
    },
    restartModel: () => {
      if (running === null) run('restart', () => api.dispatch(control({ action: 'restart' })));
      else startFollowed('restart', { kind: 'restart', model: running, preset, port: null });
    },
    fallbackModel: () => {
      run('fallback', () => api.dispatch(control({ action: 'fallback' })));
    },
    takeGpuBack: () => {
      run('takeBack', async () => {
        await api.lease.revoke();
        return undefined;
      });
    },
    startDaemon: () => {
      run('daemon', async () => {
        await api.daemon.start();
        return undefined;
      });
    },
  };
}
