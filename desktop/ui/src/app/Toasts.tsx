// The toasts: what the store describes, in the window's language, bottom right, newest on top. While
// a dialog or a side panel is open they stand at the top right instead, and on a model's page above
// its apply bar: the primary buttons of those sit at the bottom right, the page's own in its head at
// the top right, and a toast must never cover them.
import { useEffect, useMemo, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { Toaster, type ToastData } from '../components/ui/Toast';
import type { Dashboard, IbApi } from '../api';
import type { I18n } from '../i18n';
import { useI18n } from '../i18n/react';
import { contextShortWords } from '../lib/contextShort';
import { useModalOpen } from '../lib/useModalOpen';
import { useApi, useAppState, useDashboard, useStore } from './AppContext';
import { crashAccessOf } from './crashGate';
import { ENGINES, WIZARD, modelPath } from './routes';
import { engineMissing } from './setupUnderway';
import { bodyOf } from '../screens/preflight/words';
import { wordsOfToast } from './toastWords';
import type { AppStore, ToastEntry } from './store';

/**
 * The one thing a toast offers, taken where the window stands: a toast of a model stopped outside
 * asks "Why?" only with a crash folder this shell can read (`app/crashGate.ts`), and the answer is the
 * window's one crash dialog, not a second copy of it. The toast of a download that wrote its row asks
 * "Open", and opens that model's page — where the person was heading when the bytes came down. Every
 * other toast that offers something opens the logs, as it always did.
 */
function actionOf(
  entry: ToastEntry,
  dashboard: Pick<Dashboard, 'models' | 'status'> | null,
  i18n: I18n,
  api: IbApi,
  store: AppStore,
  openModel: (key: string) => void,
  openPage: (path: string) => void,
): ToastData['action'] {
  if (entry.action === undefined) return undefined;
  if (entry.action === 'whyCrash') {
    const crash = crashAccessOf(dashboard, api);
    if (crash === null) return undefined;
    return {
      label: i18n.t('crash.why'),
      onSelect: () => {
        store.dispatch({ kind: 'show-crash', path: crash.path });
      },
    };
  }
  if (entry.action === 'openEngines') {
    return {
      label: i18n.t('models.refused.openEngines'),
      onSelect: () => {
        store.dispatch({ kind: 'dismiss', id: entry.id });
        openPage(ENGINES.path);
      },
    };
  }
  if (entry.action === 'openModel') {
    // The key the toast was raised with, read where it stands: no key, no offer.
    const key = entry.modelKey ?? '';
    if (key === '' || !dashboard?.models.models.some((row) => row.key === key)) return undefined;
    return {
      label: i18n.t('notice.open'),
      onSelect: () => {
        store.dispatch({ kind: 'dismiss', id: entry.id });
        openModel(key);
      },
    };
  }
  return {
    label: i18n.t('notice.openLogs'),
    onSelect: () => {
      void api.shell.openLogs();
    },
  };
}

/** The toast region of the window. */
export function Toasts() {
  const i18n = useI18n();
  const { t } = i18n;
  const store = useStore();
  const api = useApi();
  const navigate = useNavigate();
  // The wizard has a bar of its own along the bottom edge, with its one primary action: the toasts stand above it.
  const pathname = useLocation().pathname;
  const aboveBar = pathname === WIZARD.path;
  const modal = useModalOpen();
  const entries = useAppState((state) => state.toasts);
  const dashboard = useDashboard('models', 'status');
  const toasts = useMemo(
    () =>
      entries.flatMap((entry): ToastData[] => {
        // A model's key reads as its name where the catalog knows it.
        const model = typeof entry.values?.model === 'string' ? entry.values.model : null;
        const shown = model === null ? null : (dashboard?.models.models.find((row) => row.key === model)?.display_name ?? null);
        const named = shown === null || shown === '' ? entry.values : { ...entry.values, model: shown };
        // A memory warning is worded now, in the window's language, from its figures.
        const values = entry.preflight === undefined ? named : { ...named, sentence: bodyOf(i18n, entry.preflight.facts, entry.preflight.model) };
        // The engine's own reason, where it gave one the window can say: the memory had no room.
        const short = entry.title === 'notice.modelStoppedFromOutside' && dashboard?.status.recovery?.failed_model === model ? contextShortWords(i18n, dashboard.status) : null;
        const said = wordsOfToast(entry, values, i18n);
        const toast = said === null || short === null ? said : { ...said, title: i18n.t('notice.contextTooLarge', { model: shown ?? model ?? '' }), description: short };
        if (toast === null) return [];
        const action = actionOf(
          entry,
          dashboard,
          i18n,
          api,
          store,
          (key) => {
            void navigate(modelPath(key));
          },
          (path) => {
            void navigate(path);
          },
        );
        return action === undefined ? [toast] : [{ ...toast, action }];
      }),
    // A toast's words and its one action, read next to the dashboard it was raised under.
    [entries, dashboard, i18n, api, store, navigate],
  );

  // A refused start's toast goes once the situation it told of is over: the model runs now,
  // or, for a missing engine, its row has its engine again. A model that stopped from outside is over
  // once a model runs again, that one or another: its "Why?" stays on the card and in the events.
  const stoppedSeen = useRef(new Map<string, StopSeen>());
  useEffect(() => {
    for (const entry of entries) {
      if (entry.title === 'notice.modelStoppedFromOutside') {
        if (dashboard === null) continue;
        const { over, seen } = stopOver(stoppedSeen.current.get(entry.id), dashboard.status);
        stoppedSeen.current.set(entry.id, seen);
        if (over) store.dispatch({ kind: 'dismiss', id: entry.id });
        continue;
      }
      if (entry.title !== 'models.refused.title' || entry.modelKey === undefined) continue;
      const row = dashboard?.models.models.find((candidate) => candidate.key === entry.modelKey);
      const runs = dashboard?.status.model === entry.modelKey;
      const back = entry.action === 'openEngines' && row !== undefined && !engineMissing(row);
      if (runs || back) store.dispatch({ kind: 'dismiss', id: entry.id });
    }
  }, [entries, dashboard, store]);

  return (
    <Toaster
      toasts={toasts}
      dismissLabel={t('notice.dismiss')}
      regionLabel={t('notice.region')}
      onDismiss={(id) => {
        store.dispatch({ kind: 'dismiss', id });
      }}
      className={toastPlace(pathname, aboveBar, modal)}
    />
  );
}

/** What a toast of a model stopped from outside has seen: the stop itself, and the process it was raised beside. */
export interface StopSeen {
  readonly stopped: boolean;
  readonly generation: number | null;
}

/**
 * Whether the toast of a model stopped from outside is over: a model runs again after the stop was
 * seen, or runs as another process than the one the toast was raised beside (a restart the window
 * saw only as running). A view that still runs the process that stopped is not over: the
 * dashboard catches up a moment after the notice. Answers what the toast has seen now.
 */
export function stopOver(seen: StopSeen | undefined, status: { readonly state: string; readonly process_generation?: number | null }): { readonly over: boolean; readonly seen: StopSeen } {
  const running = status.state === 'running';
  const generation = status.process_generation ?? null;
  const first: StopSeen = seen ?? { stopped: false, generation };
  const now: StopSeen = { stopped: first.stopped || !running, generation: first.generation };
  const restarted = generation !== null && first.generation !== null && generation !== first.generation;
  return { over: running && (now.stopped || restarted), seen: now };
}

/**
 * Where the toasts stand: at the top right, under the top bar, while a dialog or a side panel is
 * open, whose primary buttons are at the bottom right; above the bar along the bottom edge of the
 * wizard and of a model's page (its apply bar), so that neither the bar nor the buttons of the
 * page's head (Unload, Switch) are covered; else at the bottom right.
 */
export function toastPlace(pathname: string, aboveBar: boolean, modal: boolean): string {
  if (modal) return 'right-6! top-[calc(var(--ib-topbar-h)+16px)]! bottom-auto!';
  return aboveBar || pathname.startsWith(modelPath('')) ? 'right-6! bottom-24!' : 'right-6! bottom-6!';
}
