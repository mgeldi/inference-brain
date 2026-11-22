// The one place a start goes through, for every screen of the window. A screen calls `start(request)`
// and learns how it ended; when the daemon's memory check refuses the start with its figures, this
// provider opens the modal (one instance, for the whole window), and the modal's own ways out
// start the model again through the same function. A warning of a start that went ahead is a toast:
// the figures in the window's language, as the Start screen's list words them, and the
// daemon's own sentence only when it wrote no figures.
import { Suspense, createContext, lazy, useCallback, useContext, useRef, useState } from 'react';
import type { ReactNode } from 'react';

import { useApi, useStore } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';
import { bodyOf } from './words';
import { runStart, type Session, type StartEnd, type StartRequest, type StartResult } from './startFlow';

// The dialog is a chunk of its own: it loads when a start is held by the memory check, which keeps
// the window's first paint inside the initial-JavaScript budget (`tools/audit-config.json`).
const PreflightDialog = lazy(async () => {
  const module = await import('./PreflightDialog');
  return { default: module.PreflightDialog };
});

type Start = (request: StartRequest) => Promise<StartResult>;

const Context = createContext<Start | null>(null);

/** `start(request)`: starts the model and says how it ended. Never rejects. */
export function useStartModel(): Start {
  const start = useContext(Context);
  if (start === null) throw new Error('the memory check is missing: render inside <PreflightProvider>');
  return start;
}

function focusedElement(): HTMLElement | null {
  const active = document.activeElement;
  return active instanceof HTMLElement && active !== document.body ? active : null;
}

interface Held {
  readonly session: Session;
  readonly open: boolean;
}

/** Holds the memory-check modal for the whole window and the function every screen starts a model with. */
export function PreflightProvider({ children }: { readonly children: ReactNode }) {
  const api = useApi();
  const store = useStore();
  const i18n = useI18n();
  const [held, setHeld] = useState<Held | null>(null);
  const counter = useRef(0);
  const latest = useRef<Held | null>(null);
  latest.current = held;

  const settle = useCallback(
    (request: StartRequest, end: StartEnd, opener: HTMLElement | null): StartResult => {
      if (end.kind === 'unchanged') return end;
      if (end.kind === 'fallback') {
        const lead = i18n.t('preflight.error.fallbackRunning', { model: end.model });
        return { kind: 'fallback', words: end.cause === '' ? lead : `${lead} ${end.cause}` };
      }
      if (end.kind === 'started') {
        if (end.warning !== null) {
          const row = store.getState().dashboard?.models.models.find((candidate) => candidate.key === request.model);
          const name = row === undefined || row.display_name === '' ? request.model : row.display_name;
          const toast =
            end.facts === null
              ? { kind: 'warn' as const, title: 'preflight.warning' as const, values: { sentence: end.warning } }
              : {
                  kind: 'warn' as const,
                  title: 'preflight.warningMeasured' as const,
                  values: { sentence: bodyOf(i18n, end.facts, name) },
                  preflight: { facts: end.facts, model: name },
                };
          store.dispatch({ kind: 'toast', toast });
        }
        return { kind: 'started' };
      }
      if (end.kind === 'blocked') {
        counter.current += 1;
        setHeld({ open: true, session: { id: counter.current, request, block: end.block, measuredAt: Date.now(), opener } });
        return { kind: 'blocked', words: end.block.words };
      }
      return { kind: 'refused', words: end.words, code: end.code ?? null, port: end.port ?? null };
    },
    [store, i18n],
  );

  const start = useCallback<Start>(
    async (request) => {
      const opener = request.opener ?? focusedElement();
      return settle(request, await runStart(api, store, request), opener);
    },
    [api, store, settle],
  );

  /** The modal's own start: the modal closes when the model starts, and shows the new figures when the check refuses again. */
  const attempt = useCallback<Start>(
    async (request) => {
      const result = settle(request, await runStart(api, store, request), latest.current?.session.opener ?? null);
      if (result.kind !== 'blocked' && result.kind !== 'refused') {
        setHeld((before) => (before === null ? null : { ...before, open: false }));
        request.onRetrySettled?.(result);
      }
      return result;
    },
    [api, store, settle],
  );

  const close = useCallback(() => {
    setHeld((before) => (before === null ? null : { ...before, open: false }));
  }, []);

  return (
    <Context.Provider value={start}>
      {children}
      {held === null ? null : (
        <Suspense fallback={null}>
          <PreflightDialog open={held.open} session={held.session} onCancel={close} attempt={attempt} />
        </Suspense>
      )}
    </Context.Provider>
  );
}
