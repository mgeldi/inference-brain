// How a setting is written: a product action is a job, and a job ends in the product snapshot the
// shell pushes. `useRunAction` starts one and waits for its end; `useSetting` wraps it for one
// control: the control shows the value the person chose while the job runs and until the snapshot
// agrees, and a refusal comes back as words for the field.
import { useCallback, useEffect, useRef, useState } from 'react';

import { IbError, type GatewayInfo, type JobSnapshot, type ProductAction } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';

/** What became of an action: it went through, or the shell's own words say why not. */
export interface Outcome {
  readonly ok: boolean;
  /** The failure in the shell's words; `null` when it went through or there are none. */
  readonly message: string | null;
  /** What the shell called a refused call (`autostart_foreign_entry`, ...); the page branches on it, never on `message`. */
  readonly shell?: string | null;
  /** The job's `result` (what the diagnostic export wrote, ...). */
  readonly result: unknown;
}

/** How long a job may take before the screen stops waiting for it. */
export const JOB_WAIT_MS = 60_000;

const ENDED: ReadonlySet<JobSnapshot['status']> = new Set(['succeeded', 'failed', 'cancelled']);

function failure(message: string | null, shell: string | null = null): Outcome {
  return { ok: false, message, shell, result: null };
}

/**
 * `run(action)` starts `action` and resolves when its job has ended. A rejection of the start (a door
 * the window may not use, a daemon that is gone) and a failed job both resolve as `ok: false`; the
 * message is the shell's, never a value the action carried.
 */
export function useRunAction(): (action: ProductAction, waitMs?: number) => Promise<Outcome> {
  const api = useApi();
  const store = useStore();
  return useCallback(
    async (action, waitMs = JOB_WAIT_MS) => {
      let id: string;
      try {
        id = await api.dispatch(action);
      } catch (error) {
        return failure(error instanceof Error ? error.message : null, error instanceof IbError ? error.shell : null);
      }
      return new Promise<Outcome>((resolve) => {
        let stop: () => void = () => undefined;
        const timer = window.setTimeout(() => {
          stop();
          resolve(failure(null));
        }, waitMs);
        const look = (): void => {
          const job = store.getState().product?.jobs.find((candidate) => candidate.id === id);
          if (job === undefined || !ENDED.has(job.status)) return;
          window.clearTimeout(timer);
          stop();
          resolve(job.status === 'succeeded' ? { ok: true, message: null, result: job.result ?? null } : failure(job.error));
        };
        stop = store.subscribe(look);
        look();
      });
    },
    [api, store],
  );
}

export interface SettingMessage {
  readonly tone: 'error' | 'neutral';
  readonly text: string;
}

/** Longest the control keeps the value that was chosen when the snapshot has not caught up. */
export const SETTLE_MS = 2000;

interface Pending<T> {
  readonly value: T;
  readonly applied: boolean;
}

export interface Setting<T> {
  /** What the control shows: the chosen value while it is being written, else the snapshot's. */
  readonly value: T;
  readonly busy: boolean;
  readonly message: SettingMessage | null;
  /**
   * Whether the badge that names *when the value takes effect* stands beside the control: only from
   * a change the person made — a pending change the app has not lived through yet. A row for a
   * setting that applies at once never has one; the rule itself stays as text in the row's
   * description, not as a badge worn from load on.
   */
  readonly appliesLater: boolean;
  readonly set: (next: T) => Promise<boolean>;
  readonly clearMessage: () => void;
}

/** A setting whose written value needs a restart, or the next start of a model, to take effect. */
export function appliesLaterOnSave(restartNeeded: boolean, appliesAt: AppliesAt | undefined): boolean {
  return restartNeeded || appliesAt === 'model-start';
}

/** A saved value that does not apply at once: at the next start of a model (`default_port`). */
export type AppliesAt = 'model-start';

/**
 * One control over one write. `current` is what the snapshot says; `write` asks for `next` and
 * reports the outcome. `restartNeeded` adds the sentence that the value applies after a restart;
 * `appliesAt` the sentence that it applies the next time a model starts.
 */
export function useSetting<T>(current: T, write: (next: T) => Promise<Outcome>, restartNeeded = false, appliesAt?: AppliesAt): Setting<T> {
  const { t } = useI18n();
  const [pending, setPending] = useState<Pending<T> | null>(null);
  const [message, setMessage] = useState<SettingMessage | null>(null);
  // A change the person made that the running system has not taken yet: the row shows its badge from
  // then on. Nothing here can see the restart of the service, so the badge stands for as long as
  // this window shows the row — which is exactly the span in which the change is known to be pending.
  const [touched, setTouched] = useState(false);
  const writer = useRef(write);
  useEffect(() => {
    writer.current = write;
  });

  const set = useCallback(
    async (next: T): Promise<boolean> => {
      setPending({ value: next, applied: false });
      setMessage(null);
      const outcome = await writer.current(next);
      if (!outcome.ok) {
        setPending(null);
        setMessage({ tone: 'error', text: outcome.message ?? t('settings.common.saveFailed') });
        return false;
      }
      setPending({ value: next, applied: true });
      if (appliesLaterOnSave(restartNeeded, appliesAt)) setTouched(true);
      if (restartNeeded) setMessage({ tone: 'neutral', text: t('settings.common.savedRestart') });
      else if (appliesAt === 'model-start') setMessage({ tone: 'neutral', text: t('settings.common.savedNextStart') });
      return true;
    },
    [restartNeeded, appliesAt, t],
  );

  // An applied value is let go when the snapshot shows it, or after SETTLE_MS whatever it shows.
  const applied = pending?.applied === true;
  const chosen = pending?.value;
  useEffect(() => {
    if (!applied) return undefined;
    if (Object.is(current, chosen)) {
      setPending(null);
      return undefined;
    }
    const timer = window.setTimeout(() => {
      setPending(null);
    }, SETTLE_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [applied, chosen, current]);

  const clearMessage = useCallback(() => {
    setMessage(null);
  }, []);
  return {
    value: pending === null ? current : pending.value,
    busy: pending !== null && !pending.applied,
    message,
    appliesLater: touched,
    set,
    clearMessage,
  };
}

/** Where the public port stands, read again when the connection to the daemon changes. `undefined` while unread, `null` when there is no answer. */
export function useGateway(): GatewayInfo | null | undefined {
  const api = useApi();
  const connection = useAppState((state) => state.connection);
  const [gateway, setGateway] = useState<GatewayInfo | null | undefined>(undefined);
  useEffect(() => {
    let live = true;
    api.gateway().then(
      (info) => {
        if (live) setGateway(info);
      },
      () => {
        if (live) setGateway(null);
      },
    );
    return () => {
      live = false;
    };
  }, [api, connection]);
  return gateway;
}
