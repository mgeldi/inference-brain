// A start, followed to its end: the request becomes a product job, the job's end is read from the
// store the shell feeds, and the end is one of three things a screen has to tell apart: the model
// started (possibly with a warning to say), the memory check refused it with figures, or it was
// refused in words. Everything that starts a model goes through here, so the three ends mean the
// same on every screen.
import type { IbApi, JobId, JobSnapshot, ProductAction } from '../../api';
import { blockOf, warningFactsOf, warningOf, type PreflightBlock, type PreflightFacts } from '../../api/preflight';
import type { AppStore } from '../../app/store';

/** The preset a start asks for when the person has not chosen one: the daemon's own default. */
export const DEFAULT_PRESET = 'balanced';

/** What is started. */
export interface StartRequest {
  readonly model: string;
  /** The preset of the start; a restart keeps the running launch's. */
  readonly preset: string;
  readonly port: number | null;
  /** `start` loads `model`; `restart` runs the model that runs again, with what the catalog says now. */
  readonly kind: 'start' | 'restart' | 'restart_if_current';
  /** `"override": true` of the switch: starts it although the memory check refused it. */
  readonly override?: boolean;
  /** How the modal's retry ended, so an editor can report what happened to the saved settings. */
  readonly onRetrySettled?: (result: SettledStart) => void;
  /** Where focus returns when the modal closes, when what had focus at the call is gone by then (a list that closed). */
  readonly opener?: HTMLElement | null;
}

/** How a start ended. */
export type StartEnd =
  | { readonly kind: 'fallback'; readonly model: string; readonly cause: string }
  | { readonly kind: 'unchanged' }
  | { readonly kind: 'started'; readonly warning: string | null; readonly facts: PreflightFacts | null }
  | { readonly kind: 'blocked'; readonly block: PreflightBlock }
  /** `code` is the refusal's `error_code`, when the daemon named one the window words itself; `port` the port of a `port_in_use`. */
  | { readonly kind: 'refused'; readonly words: string; readonly code?: string | null; readonly port?: number | null };

/** Which model now runs after the daemon accepted the request. */
export type SettledStart = { readonly kind: 'started' } | { readonly kind: 'unchanged' } | { readonly kind: 'fallback'; readonly words: string };

/** How a start ended, for the screen that asked. A `blocked` start is in the modal's hands now. */
export type StartResult =
  | SettledStart
  /** `words` is the daemon's sentence, for a page that has to say what happened if the modal is left. */
  | { readonly kind: 'blocked'; readonly words: string }
  | { readonly kind: 'refused'; readonly words: string; readonly code?: string | null; readonly port?: number | null };

/** A refused start the modal is deciding. */
export interface Session {
  /** Counts up with every refusal, so that the modal starts afresh for a new measuring. */
  readonly id: number;
  readonly request: StartRequest;
  readonly block: PreflightBlock;
  /** When the check was read, as the window got it. */
  readonly measuredAt: number;
  /** What had focus when the start was asked for: focus returns there when the modal closes. */
  readonly opener: HTMLElement | null;
}

const SETTLED: readonly JobSnapshot['status'][] = ['succeeded', 'failed', 'cancelled'];

/** The words of a rejected call or a failed job; empty when it said none. */
export function wordsOf(failure: unknown): string {
  return failure instanceof Error ? failure.message.trim() : '';
}

function wordsOfJob(job: JobSnapshot): string {
  return (job.error ?? job.message).trim();
}

/** The job `id` once it has ended: at once when the store already says so, else when the next event does. */
export function followJob(store: AppStore, id: JobId): Promise<JobSnapshot> {
  const find = (): JobSnapshot | undefined => store.getState().product?.jobs.find((job) => job.id === id);
  const known = find();
  if (known !== undefined && SETTLED.includes(known.status)) return Promise.resolve(known);
  return new Promise((resolve) => {
    const stop = store.subscribe(() => {
      const job = find();
      if (job === undefined || !SETTLED.includes(job.status)) return;
      stop();
      resolve(job);
    });
  });
}

/** The end of `action` as a job: the job, or the words of the call that did not start one. */
export async function runAction(
  api: IbApi,
  store: AppStore,
  action: ProductAction,
): Promise<{ readonly job: JobSnapshot } | { readonly job: null; readonly words: string }> {
  let id: JobId;
  try {
    id = await api.dispatch(action);
  } catch (failure) {
    return { job: null, words: wordsOf(failure) };
  }
  return { job: await followJob(store, id) };
}

/** `null` when the action's job succeeded, else the words of why not (empty when it said none). */
export function failureOf(ended: Awaited<ReturnType<typeof runAction>>): string | null {
  if (ended.job === null) return ended.words;
  return ended.job.status === 'succeeded' ? null : wordsOfJob(ended.job);
}

/** The product action a request is. */
export function actionOf(request: StartRequest): ProductAction {
  if (request.kind === 'restart_if_current') {
    return { action: 'control', command: { action: 'restart_if_current', model: request.model, ...(request.override === true ? { override: true } : {}) } };
  }
  if (request.kind === 'restart' && request.override !== true) return { action: 'control', command: { action: 'restart' } };
  return {
    action: 'control',
    command: {
      action: 'start_model',
      model: request.model,
      preset: request.preset,
      port: request.port,
      ...(request.override === true ? { override: true } : {}),
    },
  };
}

/** The end of a start. */
export async function runStart(api: IbApi, store: AppStore, request: StartRequest): Promise<StartEnd> {
  const ended = await runAction(api, store, actionOf(request));
  if (ended.job === null) return { kind: 'refused', words: ended.words };
  const { job } = ended;
  if (job.status === 'succeeded') {
    if (request.kind === 'restart_if_current' && job.result !== null && typeof job.result === 'object') {
      if (Reflect.get(job.result, 'restarted') === false) return { kind: 'unchanged' };
      const active: unknown = Reflect.get(job.result, 'active_model');
      if (typeof active === 'string' && active !== '' && active !== request.model) {
        const cause: unknown = Reflect.get(job.result, 'fallback_cause');
        return { kind: 'fallback', model: active, cause: typeof cause === 'string' ? cause.trim() : '' };
      }
    }
    return { kind: 'started', warning: warningOf(job), facts: warningFactsOf(job) };
  }
  const block = blockOf(job);
  if (block !== null) return { kind: 'blocked', block };
  return { kind: 'refused', words: wordsOfJob(job), code: codeOf(job.result), port: portOf(job.result) };
}

/** The `port` a failed job's `result` names (a `port_in_use` refusal), `null` when it names none. */
export function portOf(result: unknown): number | null {
  if (typeof result !== 'object' || result === null) return null;
  const port: unknown = Reflect.get(result, 'port');
  return typeof port === 'number' && Number.isInteger(port) ? port : null;
}

/** The `error_code` of a failed job's `result`, `null` when it names none. */
export function codeOf(result: unknown): string | null {
  if (typeof result !== 'object' || result === null) return null;
  const code: unknown = Reflect.get(result, 'error_code');
  return typeof code === 'string' ? code : null;
}
