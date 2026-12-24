// The update of the app, mounted once beside the toasts: it reads what is known of a newer version
// (at the start, and again when the shell told of one), follows its download, and holds the dialog,
// a chunk of its own. The card in the sidebar and the row in Settings open it through the store.
// The download goes on when the dialog is closed; it is installed by itself only while the dialog
// is open, because installing closes the app.
import { Suspense, lazy, useEffect, useState } from 'react';

import type { JobSnapshot } from '../api';
import { useApi, useAppState, useStore } from './AppContext';

const AppUpdateDialog = lazy(async () => {
  const module = await import('./AppUpdateDialog');
  return { default: module.AppUpdateDialog };
});

function wordsOf(error: unknown): string {
  return error instanceof Error ? error.message : '';
}

export function AppUpdateLayer() {
  const api = useApi();
  const store = useStore();
  const update = useAppState((state) => state.appUpdate);
  const open = useAppState((state) => state.appUpdateOpen);
  const [sent, setSent] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [installing, setInstalling] = useState(false);
  const job = useAppState((state): JobSnapshot | null => state.product?.jobs.find((candidate) => candidate.id === sent) ?? null);
  const unread = update === null;

  useEffect(() => {
    if (!unread) return;
    api.updates?.facts().then(
      (facts) => {
        store.dispatch({ kind: 'app-update', facts });
      },
      () => undefined, // nothing is known then, and nothing is shown
    );
  }, [api, store, unread]);

  const install = (): void => {
    setFailure(null);
    setInstalling(true);
    api.updates?.install().catch((error: unknown) => {
      setInstalling(false);
      setFailure(wordsOf(error));
    });
  };

  const status = job?.status ?? null;
  useEffect(() => {
    if (status === null || status === 'queued' || status === 'running') return;
    setSent(null);
    if (status === 'failed') setFailure(job?.error ?? '');
    if (status !== 'succeeded') return;
    store.dispatch({ kind: 'app-update', facts: null }); // read again: the file is there now
    if (store.getState().appUpdateOpen) install();
    // The end of the job is what is waited for; the rest is read when it comes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status]);

  if (!open || update?.newer == null) return null;
  return (
    <Suspense fallback={null}>
      <AppUpdateDialog
        update={{ ...update, newer: update.newer }}
        job={job}
        busy={sent !== null || installing}
        failure={failure}
        onStart={() => {
          if (update.ready) {
            install();
            return;
          }
          setFailure(null);
          api.dispatch({ action: 'download_app_update' }).then(setSent, (error: unknown) => {
            setFailure(wordsOf(error));
          });
        }}
        onCancel={() => {
          if (sent !== null) void api.cancelJob(sent);
        }}
        onClose={() => {
          store.dispatch({ kind: 'show-app-update', open: false });
        }}
      />
    </Suspense>
  );
}
