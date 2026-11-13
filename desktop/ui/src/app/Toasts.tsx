// The toasts: what the store describes, in the window's language, bottom right, newest on top. While
// a dialog or a side panel is open they stand at the top right instead: the primary buttons of those
// sit at the bottom right, and a toast must never cover them (WIN-212). In the wizard and on a
// model's page they stand above the bar that holds the primary buttons: the top right of a model's
// page holds its own actions (Unload, Start).
import { useEffect, useMemo, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { Toaster, type ToastData } from '../components/ui/Toast';
import type { Dashboard, IbApi } from '../api';
import type { I18n } from '../i18n';
import { useI18n } from '../i18n/react';
import { useModalOpen } from '../lib/useModalOpen';
import { useApi, useAppState, useStore } from './AppContext';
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
  dashboard: Dashboard | null,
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
  const dashboard = useAppState((state) => state.dashboard);
  const toasts = useMemo(
    () =>
      entries.flatMap((entry): ToastData[] => {
        // A model's key reads as its name where the catalog knows it.
        const model = typeof entry.values?.model === 'string' ? entry.values.model : null;
        const shown = model === null ? null : (dashboard?.models.models.find((row) => row.key === model)?.display_name ?? null);
        const named = shown === null || shown === '' ? entry.values : { ...entry.values, model: shown };
        // A memory warning is worded now, in the window's language, from its figures.
        const values = entry.preflight === undefined ? named : { ...named, sentence: bodyOf(i18n, entry.preflight.facts, entry.preflight.model) };
        const toast = wordsOfToast(entry, values, i18n);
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
  const stoppedSeen = useRef(new Set<string>());
  useEffect(() => {
    const running = dashboard?.status.state === 'running';
    for (const entry of entries) {
      if (entry.title === 'notice.modelStoppedFromOutside') {
        // Over once a model runs again after the stop was seen, not while the stale view still runs.
        if (!running) stoppedSeen.current.add(entry.id);
        else if (stoppedSeen.current.has(entry.id)) store.dispatch({ kind: 'dismiss', id: entry.id });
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

/**
 * Where the toasts stand: at the top right, under the top bar, while a dialog or a side panel is
 * open, whose primary buttons are at the bottom right; above the bar of the wizard and of a model's
 * page, whose head holds the page's own actions at the top right; else at the bottom right.
 */
export function toastPlace(pathname: string, aboveBar: boolean, modal: boolean): string {
  if (modal) return 'right-6! top-[calc(var(--ib-topbar-h)+16px)]! bottom-auto!';
  return aboveBar || pathname.startsWith(modelPath('')) ? 'right-6! bottom-24!' : 'right-6! bottom-6!';
}
